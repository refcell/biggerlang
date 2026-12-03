import { execFileSync } from 'node:child_process'
import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const __dirname = path.dirname(fileURLToPath(import.meta.url))
const ROOT = path.resolve(__dirname, '..')
const SITE_DIR = path.join(ROOT, 'site')
const PAGES_DIR = path.join(SITE_DIR, 'docs', 'pages')
const DIST_DIR = path.join(SITE_DIR, 'docs', 'dist')
const OUT_DIR = path.join(ROOT, 'docs')
const PUBLIC_URL = 'https://refcell.github.io/biggerlang'

// Canonical page order for llms.txt and llms-full.txt
const PAGE_ORDER = [
  'index.mdx',
  'philosophy.md',
  'specs/overview.md',
  'specs/syntax/overview.md',
  'specs/syntax/lexical.md',
  'specs/syntax/identifiers.md',
  'specs/syntax/variables.md',
  'specs/syntax/expressions.md',
  'specs/syntax/operators.md',
  'specs/syntax/control-flow.md',
  'specs/syntax/modules.md',
  'specs/syntax/grammar.md',
  'specs/types/overview.md',
  'specs/types/data-types.md',
  'specs/types/refinements.md',
  'specs/types/generics-traits.md',
  'specs/types/comptime.md',
  'specs/memory/ownership.md',
  'specs/memory/views-handles.md',
  'specs/memory/linear-alloc.md',
  'specs/verification/overview.md',
  'specs/verification/contracts.md',
  'specs/verification/smt-core.md',
  'specs/verification/diagnostics.md',
  'specs/concurrency/errors-caps.md',
  'specs/concurrency/dst.md',
  'specs/showcase/overview.md',
  'specs/showcase/ringbuf.md',
  'specs/showcase/ledger.md',
  'specs/showcase/frame-parser.md',
  'specs/stdlib.md',
  'compiler/architecture.md',
  'compiler/agent-tokens.md',
  'compiler/tooling.md',
  'research/debates.md',
  'research/ledger.md',
]

function parseFrontmatter(raw) {
  const m = raw.match(/^---\r?\n([\s\S]*?)\r?\n---\r?\n?/)
  if (!m) return { title: '', description: '', body: raw.trim() }
  const fm = m[1]
  const title = (fm.match(/^title:\s*(.+)$/m)?.[1] ?? '').trim().replace(/^['"]|['"]$/g, '')
  const description = (fm.match(/^description:\s*(.+)$/m)?.[1] ?? '').trim().replace(/^['"]|['"]$/g, '')
  const body = raw.slice(m[0].length).trim()
  return { title, description, body }
}

function stripMdxComponents(md) {
  return md
    .replace(/<div[^>]*>/g, '')
    .replace(/<\/div>/g, '')
    .replace(/<a[^>]*href="([^"]+)"[^>]*>\s*<strong>([^<]+)<\/strong>\s*<span>([^<]+)<\/span>\s*<\/a>/g, '- [$2]($1) — $3')
    .replace(/<a[^>]*href="([^"]+)"[^>]*>([^<]+)<\/a>/g, '[$2]($1)')
    .replace(/\n{3,}/g, '\n\n')
    .trim()
}

function patchVocsBasePathSsr() {
  const serverFile = path.join(SITE_DIR, 'node_modules', 'vocs', '_lib', 'app', 'index.server.js')
  if (!fs.existsSync(serverFile)) {
    throw new Error(`Missing Vocs server file: ${serverFile}`)
  }
  const src = fs.readFileSync(serverFile, 'utf8')
  const patchedNeedle = 'const fullLocation = basePath && !location.startsWith(basePath)'
  if (src.includes(patchedNeedle)) {
    console.log('Vocs SSR basePath patch already applied.')
    return
  }
  const target =
    'const { basePath } = config;\n    return (_jsx(ConfigProvider, { config: config, children: _jsx(NuqsAdapter, { children: _jsx(StaticRouter, { location: location, basename: basePath,'
  const replacement =
    'const { basePath } = config;\n    const fullLocation = basePath && !location.startsWith(basePath) ? `${basePath}${location === \'/\' ? \'\' : location}` : location;\n    return (_jsx(ConfigProvider, { config: config, children: _jsx(NuqsAdapter, { children: _jsx(StaticRouter, { location: fullLocation, basename: basePath,'
  if (!src.includes(target)) {
    throw new Error('Could not locate Vocs StaticRouter line in index.server.js')
  }
  fs.writeFileSync(serverFile, src.replace(target, replacement))
  console.log('Applied Vocs SSR basePath patch for full static prerendering.')
}

function walkHtml(dir, out = []) {
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name)
    if (entry.isDirectory()) walkHtml(full, out)
    else if (entry.name.endsWith('.html')) out.push(full)
  }
  return out
}

function main() {
  console.log('1/5 Running mechanical BiggerLang LL(1) spec parser & mutant gate...')
  execFileSync(
    'python3',
    [
      path.join(ROOT, 'scripts', 'check_specs.py'),
      '--mutants',
      path.join(ROOT, 'specs', 'constitution', '02-memory-verify-effects-compiler-showcases.md'),
      PAGES_DIR,
    ],
    { stdio: 'inherit' },
  )

  console.log('2/5 Patching Vocs 1.4.1 basePath SSR prerender bug...')
  patchVocsBasePathSsr()

  console.log('3/5 Building Vocs static site...')
  execFileSync(path.join(SITE_DIR, 'node_modules', '.bin', 'vocs'), ['build'], {
    cwd: SITE_DIR,
    stdio: 'inherit',
  })

  console.log('4/5 Publishing static bundle into docs/ for GitHub Pages (main /docs)...')
  fs.rmSync(OUT_DIR, { recursive: true, force: true })
  fs.cpSync(DIST_DIR, OUT_DIR, { recursive: true })
  fs.writeFileSync(path.join(OUT_DIR, '.nojekyll'), '')

  // Fix Vocs's hidden LLM banner hrefs to include /biggerlang prefix
  for (const htmlFile of walkHtml(OUT_DIR)) {
    const html = fs.readFileSync(htmlFile, 'utf8')
    const fixed = html
      .replaceAll('href="/llms.txt"', 'href="/biggerlang/llms.txt"')
      .replaceAll('href="/llms-full.txt"', 'href="/biggerlang/llms-full.txt"')
    if (fixed !== html) fs.writeFileSync(htmlFile, fixed)
  }

  console.log('5/5 Generating Tempo-style agent artifacts (llms.txt, llms-full.txt, SKILL.md, per-page .md)...')
  const llmsLines = [
    '# BiggerLang v0.1 Specification',
    '',
    '> A declarative, Go-fast, natively verifiable systems language built for humans and coding agents.',
    '',
    `- Agent skill guide: ${PUBLIC_URL}/SKILL.md`,
    `- Full concatenated specification: ${PUBLIC_URL}/llms-full.txt`,
    `- Canonical repository: https://github.com/refcell/biggerlang`,
    '',
    '## Pages',
    '',
  ]

  const fullChunks = [
    '# BiggerLang v0.1 Complete Specification Corpus',
    '',
    `Canonical site: ${PUBLIC_URL}`,
    '',
  ]

  let exported = 0
  for (const rel of PAGE_ORDER) {
    const srcPath = path.join(PAGES_DIR, rel)
    if (!fs.existsSync(srcPath)) {
      throw new Error(`Missing ordered page: ${rel}`)
    }
    const raw = fs.readFileSync(srcPath, 'utf8')
    const { title, description, body } = parseFrontmatter(raw)
    const cleanMd = rel.endsWith('.mdx') ? stripMdxComponents(body) : body
    const route = rel === 'index.mdx' ? '' : '/' + rel.replace(/\.(md|mdx)$/, '')
    const mdRel = rel === 'index.mdx' ? 'index.md' : rel.replace(/\.mdx$/, '.md')
    const mdOut = path.join(OUT_DIR, mdRel)
    fs.mkdirSync(path.dirname(mdOut), { recursive: true })
    const pageHeader = [
      `# ${title || 'BiggerLang'}`,
      '',
      `> Source: ${PUBLIC_URL}${route || '/'}`,
      description ? `> ${description}` : '',
      '',
    ]
      .filter(Boolean)
      .join('\n')
    const pageContent = cleanMd.startsWith('# ') ? `> Source: ${PUBLIC_URL}${route || '/'}\n\n${cleanMd}\n` : `${pageHeader}\n${cleanMd}\n`
    fs.writeFileSync(mdOut, pageContent)
    exported++

    const descSuffix = description ? `: ${description}` : ''
    llmsLines.push(`- [${title || route || 'Introduction'}](${PUBLIC_URL}/${mdRel})${descSuffix}`)

    fullChunks.push(`---\n<!-- PAGE: ${route || '/'} -->\n\n${pageContent}`)
  }

  fs.writeFileSync(path.join(OUT_DIR, 'llms.txt'), llmsLines.join('\n') + '\n')
  fs.writeFileSync(path.join(OUT_DIR, 'llms-full.txt'), fullChunks.join('\n'))
  fs.copyFileSync(path.join(ROOT, 'SKILL.md'), path.join(OUT_DIR, 'SKILL.md'))

  // Sanity check that index.html is actually SSR prerendered (not empty <div id="app"></div>!)
  const indexHtml = fs.readFileSync(path.join(OUT_DIR, 'index.html'), 'utf8')
  if (indexHtml.includes('<div id="app"></div>')) {
    throw new Error('SSR prerender check FAILED: docs/index.html has an empty #app root!')
  }
  console.log(`Built docs/ cleanly: ${exported} raw .md pages, llms.txt, llms-full.txt, SKILL.md, and full SSR HTML (${indexHtml.length} B index.html).`)
}

main()
