import { test, expect } from '@playwright/test';

// Smoke only. Does the document load, does its script run without throwing,
// and did the CSP block anything it needs. Nothing here describes how a screen
// should look or behave — that belongs in `tests/feature`, which is disposable
// once the feature has been checked by hand.
//
// Run with `npm run test:smoke`. This file is meant to survive; feature specs
// are not.
//
// One project is enough: smoke asks whether the document boots, not how it
// looks at a given DPI, so the colour/scale variants would only triple the run.
//
// The marker differs per document because "it booted" means different things:
// the tray is a Vue app, so `.tray-card` cannot exist until the component
// actually rendered — a static `#app` div alone no longer counts. The startup
// page is static HTML that Rust updates through `eval`, so it has no mounted
// root; its card is the deepest structural signal the document itself offers.
for (const { path, marker } of [
  { path: '/index.html', marker: '.shell .card' },
  { path: '/tray.html', marker: '#app .tray-card' },
]) {
  test(`${path} opens with no page error and no blocked request`, async ({ page }, testInfo) => {
    test.skip(testInfo.project.name !== 'light', 'smoke runs once');
    const errors = [];
    page.on('pageerror', error => errors.push(error.message));
    await page.addInitScript(() => {
      window.__blocked = [];
      document.addEventListener('securitypolicyviolation', event => {
        window.__blocked.push(`${event.violatedDirective} ${event.blockedURI}`);
      });
    });

    const response = await page.goto(path);
    expect(response?.status()).toBe(200);
    // Waiting (not sampling once) is what separates "rendered" from "the
    // document loaded and its script happened to be slower than this check".
    await page.waitForSelector(marker, { state: 'attached' });

    const blocked = await page.evaluate(() => window.__blocked);
    expect(blocked).toEqual([]);
    expect(errors).toEqual([]);
  });
}
