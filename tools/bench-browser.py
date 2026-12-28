"""Measure elapsed time to hydration for the same pages as bench.sh."""

import base64
import hashlib
import json
import os
import statistics
import subprocess
import sys
from urllib.parse import urlsplit

from playwright.sync_api import sync_playwright


def chromium_args():
    cert = os.getenv("BENCH_CA_CERT")
    if not cert:
        return []
    key = subprocess.check_output(["openssl", "x509", "-in", cert, "-pubkey", "-noout"])
    der = subprocess.check_output(["openssl", "pkey", "-pubin", "-outform", "DER"], input=key)
    pin = base64.b64encode(hashlib.sha256(der).digest()).decode()
    return [f"--ignore-certificate-errors-spki-list={pin}"]


def measure(page, url):
    response = page.goto(url, wait_until="domcontentloaded")
    if not response or response.status != 200 or page.url != url:
        raise RuntimeError(f"Unexpected response for {url}")
    page.locator(".initial-loading-shell").wait_for(state="hidden")
    page.wait_for_function("window.hydratedAt !== undefined")
    path = urlsplit(url).path.rstrip("/")
    if path.startswith("/games/") and path.count("/") >= 3:
        page.locator(".game-detail-title-wrap").first.wait_for(state="visible")
    return round(page.evaluate("window.hydratedAt"))


def benchmark(target, pages):
    with sync_playwright() as playwright:
        browser = playwright.chromium.launch(args=chromium_args())
        context = browser.new_context(viewport={"width": 1440, "height": 900})
        if cookie := os.getenv("BENCH_COOKIE"):
            name, value = cookie.split("=", 1)
            context.add_cookies([{"name": name, "value": value, "url": target, "httpOnly": True}])
        page = context.new_page()
        errors = []
        page.on("pageerror", errors.append)
        page.add_init_script("""
            document.addEventListener('DOMContentLoaded', () => {
                const overlay = document.querySelector('.initial-loading-shell');
                if (!overlay) return;
                const check = () => {
                    if (overlay.classList.contains('is-hidden') && !window.hydratedAt) {
                        window.hydratedAt = performance.now();
                    }
                };
                new MutationObserver(check).observe(overlay, {attributes: true});
                check();
            });
        """)
        results = []
        for name, url in zip(pages[::2], pages[1::2], strict=True):
            first = measure(page, url)
            warm = statistics.median(measure(page, url) for _ in range(5))
            if errors:
                raise RuntimeError(f"Browser error on {name}: {errors[0]}")
            print(f"  {name:<30} {first:>5} ms first  {warm:>5} ms warm", file=sys.stderr)
            results.append(dict(name=name, first_ms=first, warm_ms=warm))
        browser.close()
        return results


if __name__ == "__main__":
    print(json.dumps(benchmark(sys.argv[1], sys.argv[2:])))
