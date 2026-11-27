/** Keep manual navigation inside the sandboxed, offline document. */
export function installGuideNavigation(doc: Document, initialSection?: string | null) {
  const article = doc.querySelector("article");
  const nav = doc.querySelector("nav");
  const links = Array.from(nav?.querySelectorAll<HTMLAnchorElement>('a[href^="#"]') ?? []);
  const sections = links.flatMap(link => {
    const section = doc.getElementById(link.getAttribute("href")!.slice(1));
    return section ? [{ link, section }] : [];
  });
  let current: HTMLAnchorElement | null = null;
  let jumpPosition: number | null = null;

  function select(section: Element) {
    const link = sections.find(entry => entry.section === section)?.link;
    if (!link || link === current) return;
    current?.removeAttribute("aria-current");
    link.setAttribute("aria-current", "location");
    current = link;
    if (nav) {
      const bounds = nav.getBoundingClientRect();
      const position = link.getBoundingClientRect();
      if (position.top < bounds.top) nav.scrollTop -= bounds.top - position.top;
      else if (position.bottom > bounds.bottom) nav.scrollTop += position.bottom - bounds.bottom;
    }
  }

  function jump(section: HTMLElement) {
    section.scrollIntoView?.({ block: "start" });
    jumpPosition = article?.scrollTop ?? null;
    select(section);
  }

  const initial = initialSection ? doc.getElementById(initialSection) : null;
  if (initial) jump(initial);
  else if (sections.length) select(sections[0].section);

  article?.addEventListener("scroll", () => {
    if (!sections.length || jumpPosition === article.scrollTop) return;
    jumpPosition = null;
    const bottom = article.scrollHeight - article.clientHeight;
    if (bottom > 0 && article.scrollTop >= bottom - 1) {
      select(sections[sections.length - 1].section);
      return;
    }
    const top = article.getBoundingClientRect().top + 24;
    let active = sections[0].section;
    for (const { section } of sections) {
      if (section.getBoundingClientRect().top <= top) active = section;
    }
    select(active);
  }, { passive: true });

  doc.addEventListener("click", event => {
    const element = event.target as Element | null;
    const link = element?.closest?.("a[href]");
    if (!link) return;
    const href = link.getAttribute("href");
    // Never let an internal manual link navigate the WebView or iframe away.
    event.preventDefault();
    if (href?.startsWith("#") && href.length > 1) {
      const target = doc.getElementById(href.slice(1));
      if (target) jump(target);
    }
  });
}
