import { describe, expect, it, vi } from "vitest";
import { installGuideNavigation } from "./guideNavigation";

function handbook() {
  const doc = document.implementation.createHTMLDocument("Handbuch");
  doc.body.innerHTML = `<nav><a href="#start">Start</a><a href="#api"><span>API</span></a><a href="#fehlend">Fehlend</a></nav>
    <article><section id="start">Start</section><section id="api">Ziel</section></article>`;
  return doc;
}

function click(link: Element) {
  const event = new MouseEvent("click", { bubbles: true, cancelable: true });
  expect(link.dispatchEvent(event)).toBe(false);
  expect(event.defaultPrevented).toBe(true);
}

describe("offline handbook navigation", () => {
  it("keeps a clicked section selected after the pointer leaves and updates on the next selection", () => {
    const doc = handbook();
    const target = doc.getElementById("api")!;
    target.scrollIntoView = vi.fn();
    installGuideNavigation(doc);
    expect(doc.querySelector('nav a[href="#start"]')?.getAttribute("aria-current")).toBe("location");
    click(doc.querySelector('a[href="#api"] span')!);
    const link = doc.querySelector('nav a[href="#api"]')!;
    link.dispatchEvent(new MouseEvent("mouseout", { bubbles: true }));
    expect(link.getAttribute("aria-current")).toBe("location");
    expect(doc.querySelectorAll("nav [aria-current]")).toHaveLength(1);
    expect(target.scrollIntoView).toHaveBeenCalledWith({ block: "start" });
    click(doc.querySelector('a[href="#start"]')!);
    expect(link.hasAttribute("aria-current")).toBe(false);
  });

  it("keeps the current section when a link target is missing", () => {
    const doc = handbook();
    installGuideNavigation(doc, "api");
    click(doc.querySelector('a[href="#fehlend"]')!);
    expect(doc.querySelector('a[aria-current="location"]')?.getAttribute("href")).toBe("#api");
  });

  it("also changes the current section when the article is scrolled", () => {
    const doc = handbook();
    const article = doc.querySelector("article")!;
    const target = doc.getElementById("api")!;
    target.getBoundingClientRect = () => new DOMRect(0, 450 - article.scrollTop, 200, 200);
    installGuideNavigation(doc);
    article.scrollTop = 500;
    article.dispatchEvent(new Event("scroll"));
    expect(doc.querySelector('a[aria-current="location"]')?.getAttribute("href")).toBe("#api");
  });
});
