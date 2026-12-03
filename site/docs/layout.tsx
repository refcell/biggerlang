import { useEffect, useRef, useState, type PropsWithChildren } from 'react'
import { useLocation } from 'react-router'

import './styles.css'

const BASE_PATH = '/biggerlang'

function pageMarkdownHref(pathname: string): string {
  let rel = pathname
  if (rel.startsWith(BASE_PATH)) {
    rel = rel.slice(BASE_PATH.length)
  }
  rel = rel.replace(/\/+$/, '')
  if (!rel || rel === '/') {
    return `${BASE_PATH}/index.md`
  }
  return `${BASE_PATH}${rel}.md`
}

export default function Layout({ children }: PropsWithChildren) {
  const location = useLocation()
  const [copied, setCopied] = useState(false)
  const timerRef = useRef<number | null>(null)
  const mdHref = pageMarkdownHref(location.pathname)

  useEffect(() => {
    return () => {
      if (timerRef.current !== null) {
        window.clearTimeout(timerRef.current)
      }
    }
  }, [])

  function markCopied() {
    setCopied(true)
    if (timerRef.current !== null) {
      window.clearTimeout(timerRef.current)
    }
    timerRef.current = window.setTimeout(() => {
      setCopied(false)
      timerRef.current = null
    }, 1500)
  }

  async function copyPageMarkdown() {
    try {
      const res = await fetch(mdHref)
      if (!res.ok) throw new Error('missing md')
      const text = await res.text()
      await navigator.clipboard.writeText(text)
      markCopied()
    } catch {
      const article = document.querySelector('article')
      if (article) {
        await navigator.clipboard.writeText(article.textContent ?? '')
        markCopied()
      }
    }
  }

  return (
    <>
      {children}
      <div className="bl-page-tools" role="region" aria-label="Agent and Markdown tools">
        <button type="button" onClick={copyPageMarkdown}>
          {copied ? 'Copied Markdown' : 'Copy Markdown'}
        </button>
        <a href={mdHref} target="_blank" rel="noreferrer">
          Raw .md
        </a>
        <a href={`${BASE_PATH}/llms.txt`} target="_blank" rel="noreferrer">
          llms.txt
        </a>
        <a href={`${BASE_PATH}/SKILL.md`} target="_blank" rel="noreferrer">
          SKILL.md
        </a>
      </div>
    </>
  )
}
