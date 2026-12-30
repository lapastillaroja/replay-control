// Run after the production Hugo build: node tools/branding.cjs [public-dir]
// Requires Playwright with Chromium, ImageMagick 7 and a Japanese font.
// The checked-in output keeps these tools out of the Pages deployment.
const { chromium } = require("playwright");
const { execFileSync } = require("node:child_process");
const { resolve, join } = require("node:path");
const { mkdirSync, readFileSync } = require("node:fs");

const built = resolve(process.argv[2] || "public");
const assets = resolve(__dirname, "../static");
const cardStyle = `
  body { display:flex; flex-direction:column; align-items:center; height:630px; overflow:hidden }
  .wordmark { width:474px; margin-top:30px }
  html:lang(en) h1, html:lang(es) h1, html:lang(ja) h1 {
    font:700 46px/1.2 Jost, sans-serif; letter-spacing:-.045em; margin:10px 0 16px;
  }
  html:lang(es) h1 { font-size:41px; line-height:55px }
  html:lang(ja) h1 { font:700 39px/55px "Noto Sans CJK JP", "IPA Gothic", sans-serif }
  em { color:#e74120 }
  .stage { width:500px; height:380px }
  .dots { inset:-9% -64%; background-size:14px 14px }
  .sun { width:77%; top:0; right:8% }
  .tv { right:1% }
  .phone { left:0; bottom:3% }
  .spark { left:-28%; top:15%; width:10% }
  .spark.small { left:120%; top:69%; width:7% }
  .domain { margin-top:17px; font:500 25px/1.4 Jost; letter-spacing:.025em }
`;

async function cards(browser) {
  const page = await browser.newPage({
    offline: true,
    viewport: { width: 1200, height: 630 },
  });
  await page.route("**/*", (route) => {
    const url = new URL(route.request().url());
    if (
      route.request().resourceType() === "script" ||
      url.hostname !== "replaycontrol.com"
    )
      return route.abort();
    const path = url.pathname.endsWith("/")
      ? url.pathname + "index.html"
      : url.pathname;
    return route.fulfill({ path: join(built, path) });
  });
  for (const lang of ["en", "es", "ja"]) {
    await page.goto(
      "https://replaycontrol.com/" + (lang === "en" ? "" : lang + "/"),
    );
    await page.evaluate(() => {
      const logo = document.querySelector(".brand img");
      logo.className = "wordmark";
      const title = document.querySelector("h1");
      title.querySelector("br").replaceWith(" ");
      const domain = document.createElement("div");
      domain.className = "domain";
      domain.textContent = location.hostname;
      document.body.replaceChildren(
        logo,
        title,
        document.querySelector(".stage"),
        domain,
      );
    });
    await page.addStyleTag({ content: cardStyle });
    await page.evaluate(async () => {
      await document.fonts.ready;
      await Promise.all([...document.images].map((image) => image.decode()));
    });
    await page.screenshot({ path: join(assets, "social", lang + ".png") });
  }
}

async function icons(browser) {
  const page = await browser.newPage({ offline: true });
  const work = resolve(__dirname, "../resources/icons");
  mkdirSync(work, { recursive: true });

  async function draw(source, type) {
    const data = readFileSync(source).toString("base64");
    await page.setContent(`<style>body{margin:0;background:#151b30}</style>
      <img style="display:block;width:100vw" src="data:image/${type};base64,${data}">`);
    await page.evaluate(() => document.images[0].decode());
  }
  async function exportIcon(size, path) {
    await page.setViewportSize({ width: size, height: size });
    await page.screenshot({ path });
  }

  await draw(join(assets, "icon.svg"), "svg+xml");
  const frames = [];
  for (const size of [16, 32, 48]) {
    const path = join(work, "joystick-" + size + ".png");
    await exportIcon(size, path);
    frames.push(path);
  }
  execFileSync("magick", [...frames, join(assets, "favicon.ico")]);

  await draw(
    resolve(__dirname, "../assets/images/rc-arcade-knight.png"),
    "png",
  );
  await exportIcon(180, join(assets, "apple-touch-icon.png"));
  await exportIcon(192, join(assets, "icon-192.png"));
  await exportIcon(512, join(assets, "icon-512.png"));
}

(async () => {
  const browser = await chromium.launch();
  try {
    await cards(browser);
    await icons(browser);
  } finally {
    await browser.close();
  }
})();
