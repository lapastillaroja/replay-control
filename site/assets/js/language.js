// Explicit translated links always open in their own language.
const preferredLanguage = "replay-control.site.language";
const pages = new Map(
  Array.from(document.querySelectorAll("link[hreflang]"), (link) => [
    link.hreflang,
    link.href,
  ]),
);
const current = new URL(location.href);
if (
  current.pathname === new URL(pages.get("en")).pathname &&
  current.searchParams.get("lang") !== "en"
) {
  let saved;
  try {
    saved = localStorage.getItem(preferredLanguage);
  } catch {
    // Browser storage can be disabled.
  }
  const languages = [saved, ...(navigator.languages || [navigator.language])];
  const language = languages
    .map((code) => code?.toLowerCase().split("-")[0])
    .find((code) => pages.has(code));
  if (language && language !== "en") {
    location.replace(pages.get(language) + location.search + location.hash);
  }
}
