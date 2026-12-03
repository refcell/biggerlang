import fs from 'node:fs'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import { bundledLanguages } from 'shiki'
import { defineConfig } from 'vocs'

const __dirname = path.dirname(fileURLToPath(import.meta.url))
const biggerlangGrammar = JSON.parse(
  fs.readFileSync(path.join(__dirname, 'biggerlang.tmLanguage.json'), 'utf8'),
)

const ebnfGrammar = {
  name: 'ebnf',
  scopeName: 'source.ebnf',
  patterns: [
    { name: 'comment.block.ebnf', begin: '\\(\\*', end: '\\*\\)' },
    { name: 'string.quoted.double.ebnf', begin: '"', end: '"' },
    { name: 'keyword.operator.ebnf', match: '=|\\||\\.|\\{|\\}|\\[|\\]|\\(|\\)|…' },
    { name: 'entity.name.type.ebnf', match: '\\b[A-Z][A-Za-z0-9_]*\\b' },
  ],
}

const collapseSidebarItems = (items: any[]): any[] =>
  items.map((item) =>
    item.items
      ? {
          ...item,
          collapsed: item.collapsed ?? true,
          items: collapseSidebarItems(item.items),
        }
      : item,
  )

export default defineConfig({
  aiCta: false,
  basePath: '/biggerlang',
  rootDir: 'docs',
  title: 'BiggerLang',
  titleTemplate: '%s · BiggerLang',
  description:
    'A declarative, Go-fast, natively verifiable systems language engineered for humans and coding agents.',
  iconUrl: '/favicon.svg',
  logoUrl: {
    light: '/logo-light.svg',
    dark: '/logo-dark.svg',
  },
  editLink: {
    pattern: 'https://github.com/refcell/biggerlang/edit/main/site/docs/pages/:path',
    text: 'Edit on GitHub',
  },
  markdown: {
    code: {
      langs: [...Object.keys(bundledLanguages), biggerlangGrammar as any, ebnfGrammar as any],
    },
  },
  topNav: [
    { text: 'Introduction', link: '/' },
    { text: 'Specifications', link: '/specs/overview' },
    { text: 'Showcases', link: '/specs/showcase/overview' },
    { text: 'Compiler', link: '/compiler/architecture' },
    { text: 'Research', link: '/research/debates' },
    { text: 'llms.txt', link: 'https://refcell.github.io/biggerlang/llms.txt' },
    { text: 'GitHub', link: 'https://github.com/refcell/biggerlang' },
  ],
  socials: [
    {
      icon: 'github',
      link: 'https://github.com/refcell/biggerlang',
    },
  ],
  sidebar: {
    '/': [
      {
        text: 'Introduction',
        link: '/',
      },
      {
        text: 'Philosophy',
        link: '/philosophy',
      },
      {
        text: 'Specifications',
        collapsed: false,
        items: collapseSidebarItems([
          { text: 'Overview', link: '/specs/overview' },
          {
            text: 'Syntax',
            collapsed: false,
            items: [
              { text: 'Overview', link: '/specs/syntax/overview' },
              { text: 'Lexical & Comments', link: '/specs/syntax/lexical' },
              { text: 'Identifiers & Paths', link: '/specs/syntax/identifiers' },
              { text: 'Variables & Bindings', link: '/specs/syntax/variables' },
              { text: 'Expressions & Statements', link: '/specs/syntax/expressions' },
              { text: 'Operators', link: '/specs/syntax/operators' },
              { text: 'Control Flow', link: '/specs/syntax/control-flow' },
              { text: 'Modules & Packages', link: '/specs/syntax/modules' },
              { text: 'Complete LL(1) Grammar', link: '/specs/syntax/grammar' },
            ],
          },
          {
            text: 'Type System',
            items: [
              { text: 'Overview & Primitives', link: '/specs/types/overview' },
              { text: 'Structs, Enums & Views', link: '/specs/types/data-types' },
              { text: 'Refinement Types', link: '/specs/types/refinements' },
              { text: 'Dependent Types', link: '/specs/types/dependent-types' },
              { text: 'Generics, Traits & Coherence', link: '/specs/types/generics-traits' },
              { text: 'Compile-Time Execution', link: '/specs/types/comptime' },
            ],
          },
          {
            text: 'Memory & Ownership',
            items: [
              { text: 'Value Semantics & Modes', link: '/specs/memory/ownership' },
              { text: 'Views, Projections & Handles', link: '/specs/memory/views-handles' },
              { text: 'Linear Resources & Allocation', link: '/specs/memory/linear-alloc' },
            ],
          },
          {
            text: 'Formal Verification',
            items: [
              { text: 'Overview & Proof Tiers', link: '/specs/verification/overview' },
              { text: 'Contracts & Invariants', link: '/specs/verification/contracts' },
              { text: 'SMT Semantics & Core', link: '/specs/verification/smt-core' },
              { text: 'Diagnostics & Counterexamples', link: '/specs/verification/diagnostics' },
            ],
          },
          {
            text: 'Effects, Concurrency & DST',
            items: [
              { text: 'Errors & Capabilities', link: '/specs/concurrency/errors-caps' },
              { text: 'Concurrency & DST', link: '/specs/concurrency/dst' },
            ],
          },
          {
            text: 'Syntax Showcase',
            collapsed: false,
            items: [
              { text: 'Conformance Gate', link: '/specs/showcase/overview' },
              { text: 'Bounded Ring Buffer', link: '/specs/showcase/ringbuf' },
              { text: 'Verified Ledger Transfer', link: '/specs/showcase/ledger' },
              { text: 'Bounded Frame Parser', link: '/specs/showcase/frame-parser' },
            ],
          },
          { text: 'Built-Ins & Standard Library', link: '/specs/stdlib' },
        ]),
      },
      {
        text: 'Compiler & Agents',
        collapsed: false,
        items: [
          { text: 'Go-Speed Architecture', link: '/compiler/architecture' },
          { text: 'Agent Ergonomics & Tokens', link: '/compiler/agent-tokens' },
          { text: 'Tooling & Roadmap', link: '/compiler/tooling' },
        ],
      },
      {
        text: 'Research & Debates',
        collapsed: false,
        items: [
          { text: 'Adversarial Debates', link: '/research/debates' },
          { text: 'Resolution Ledger', link: '/research/ledger' },
        ],
      },
    ],
  },
})
