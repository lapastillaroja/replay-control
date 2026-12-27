const menu = document.querySelector("#menu");
const closeMenu = () => menu.setAttribute("aria-expanded", "false");
menu.addEventListener("click", () => {
  menu.setAttribute(
    "aria-expanded",
    menu.getAttribute("aria-expanded") !== "true",
  );
});
document.querySelector("#nav").addEventListener("click", closeMenu);
document.addEventListener("keydown", (event) => {
  if (event.key === "Escape" && menu.getAttribute("aria-expanded") === "true") {
    closeMenu();
    menu.focus();
  }
});

const phone = document.querySelector("#current");
for (const step of document.querySelectorAll("#steps details")) {
  step.addEventListener("toggle", () => {
    if (!step.open) return;
    phone.src = step.dataset.src;
    phone.alt = step.querySelector("summary").innerText;
  });
}

const screens = document.querySelectorAll(".tabs a");
const preview = document.querySelector(".window");
const study = preview.querySelector("img");
const mobile = preview.querySelector("source");
for (const screen of screens) {
  screen.addEventListener("click", (event) => {
    if (event.metaKey || event.ctrlKey || event.shiftKey) return;
    event.preventDefault();
    for (const item of screens)
      item.setAttribute("aria-current", item === screen);
    mobile.srcset = screen.dataset.mobile;
    study.src = screen.href;
    study.alt = screen.textContent;
    preview.href = screen.href;
  });
}

const dialog = document.querySelector("dialog");
const enlarged = dialog.querySelector("img");
preview.addEventListener("click", (event) => {
  if (!dialog.showModal || event.metaKey || event.ctrlKey || event.shiftKey)
    return;
  event.preventDefault();
  enlarged.src = matchMedia(mobile.media).matches ? mobile.srcset : study.src;
  enlarged.alt = study.alt;
  dialog.showModal();
  dialog.scrollTop = 0;
});
dialog.querySelector("button").addEventListener("click", () => dialog.close());
dialog.addEventListener("click", (event) => {
  if (event.target === dialog) dialog.close();
});

for (const link of document.querySelectorAll(".languages a")) {
  link.addEventListener("click", (event) => {
    if (event.metaKey || event.ctrlKey || event.shiftKey) return;
    const query = new URLSearchParams(location.search);
    query.delete("lang");
    try {
      localStorage.setItem(preferredLanguage, link.hreflang);
    } catch {
      if (link.hreflang === "en") query.set("lang", "en");
    }
    link.search = query.toString();
    link.hash = location.hash;
  });
}

for (const button of document.querySelectorAll(".command button")) {
  const code = button.previousElementSibling;
  const label = button.textContent;
  let reset;
  button.hidden = false;
  button.addEventListener("click", async () => {
    try {
      await navigator.clipboard.writeText(code.textContent);
      button.textContent = button.dataset.copied;
    } catch {
      window.getSelection().selectAllChildren(code);
      button.textContent = button.dataset.select;
    }
    clearTimeout(reset);
    reset = setTimeout(() => (button.textContent = label), 2500);
  });
}
