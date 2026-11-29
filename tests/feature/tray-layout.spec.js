import fs from 'node:fs';
import { test, expect } from '@playwright/test';

// The installed app is also served the header from `app.security.csp`, and the
// webview intersects it with the page's meta tag. A directive only in the meta
// tag is blocked in the packaged build while every preview stays green.
const HEADER_CSP = JSON.parse(fs.readFileSync('src-tauri/tauri.conf.json', 'utf8')).app.security.csp;

test('the shipped header policy does not block the tray icon, styles or script', async ({ page }, info) => {
  await page.route('**/*', async route => {
    if (route.request().resourceType() !== 'document') return route.continue();
    const response = await route.fetch();
    await route.fulfill({ response, headers: { ...response.headers(), 'content-security-policy': HEADER_CSP } });
  });
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  await openTray(page, info.project.name);
  const state = await page.evaluate(() => ({
    csp: window.__cspErrors,
    icon: document.querySelector('.tray-head img')?.naturalWidth ?? 0,
    styled: getComputedStyle(document.querySelector('.tray-card')).borderRadius,
  }));
  expect(state.csp).toEqual([]);
  // naturalWidth stays 0 when the image request is refused, which is how a
  // missing img-src shows up: a blank square rather than an error.
  expect(state.icon).toBeGreaterThan(0);
  expect(state.styled).not.toBe('0px');
  expect(errors).toEqual([]);
});

async function openTray(page, projectName, maxHeight = 900) {
  await page.addInitScript(({ maxHeight }) => {
    window.__trayActions = [];
    window.__cspErrors = [];
    document.addEventListener('securitypolicyviolation', event => window.__cspErrors.push(event.violatedDirective));
    let enabled = false;
    const publish = () => window.__setTrayState?.({
      ready: true, starting: false, healthy: true, canRestart: true,
      endpoint: '127.0.0.1:30141', version: '0.15.0', label: 'Isolated UI fixture',
      startedAt: Date.now() - 90_000,
      autostart: { enabled, error: null }, maxHeight,
    });
    // Only simulate intercepted native signals; never use real Tauri/Run values.
    window.open = url => {
      const action = new URL(url).pathname.slice(1);
      window.__trayActions.push(action);
      if (action === 'ready') queueMicrotask(publish);
      if (action === 'autostart-toggle') { enabled = !enabled; queueMicrotask(publish); }
      return null;
    };
  }, { maxHeight });
  await page.goto('/tray.html');
  await expect(page.getByRole('switch', { name: '开机自启' })).toBeEnabled();
  if (projectName.includes('large-font')) await page.evaluate(() => { document.documentElement.style.fontSize = '26px'; });
  await page.evaluate(() => document.fonts.ready);
  return fitViewport(page, maxHeight);
}

async function fitViewport(page, maxHeight) {
  let previous = '';
  for (let attempt = 0; attempt < 8; attempt++) {
    await page.waitForTimeout(50);
    const action = await page.evaluate(() => window.__trayActions.filter(value => value.startsWith('resize-')).at(-1));
    expect(action).toMatch(/^resize-\d+-\d+$/);
    if (action === previous) return action;
    previous = action;
    const [, width, height] = action.split('-').map(Number);
    await page.setViewportSize({ width, height: Math.min(height, maxHeight) });
  }
  throw new Error('Tray sizing failed to settle');
}

test('content-fit menu has no overflow, blank footer, underlined labels or CSP errors', async ({ page }, info) => {
  const errors = [];
  page.on('pageerror', error => errors.push(error.message));
  const natural = await openTray(page, info.project.name);
  const geometry = await page.evaluate(() => {
    const card = document.querySelector('.tray-card'), quit = document.querySelector('#action-quit');
    const wrapper = document.querySelector('.tray-wrapper');
    return {
      cardHeight: card.clientHeight, contentHeight: card.scrollHeight,
      cardWidth: card.clientWidth, contentWidth: card.scrollWidth,
      bottomGap: card.getBoundingClientRect().bottom - quit.getBoundingClientRect().bottom,
      wrapperHeight: wrapper.getBoundingClientRect().height, viewportHeight: innerHeight,
      wrapperWidth: wrapper.getBoundingClientRect().width, viewportWidth: innerWidth,
      decorations: [...document.querySelectorAll('.action-label')].map(node => getComputedStyle(node).textDecorationLine),
      csp: window.__cspErrors, resizes: window.__trayActions.filter(value => value.startsWith('resize-')).length,
    };
  });
  expect(geometry.contentHeight).toBeLessThanOrEqual(geometry.cardHeight + 1);
  expect(geometry.contentWidth).toBeLessThanOrEqual(geometry.cardWidth + 1);
  expect(geometry.bottomGap).toBeGreaterThanOrEqual(6);
  expect(geometry.bottomGap).toBeLessThanOrEqual(10);
  expect(geometry.wrapperHeight).toBeLessThanOrEqual(geometry.viewportHeight);
  expect(geometry.viewportHeight - geometry.wrapperHeight).toBeLessThan(1.1);
  // The window hugs the measured content; the measurement is rounded up, so
  // compare with a sub-pixel tolerance rather than demanding equal numbers.
  expect(Math.abs(geometry.viewportWidth - geometry.wrapperWidth)).toBeLessThanOrEqual(1);
  // A menu wider than it is tall is the "squat" regression: the card must stay
  // vertical now that its width follows the content instead of a fixed 256.
  expect(geometry.wrapperHeight).toBeGreaterThan(geometry.wrapperWidth);
  expect(geometry.decorations.every(value => value === 'none')).toBe(true);
  expect(geometry.resizes).toBeLessThan(8);
  expect(geometry.csp).toEqual([]);
  expect(errors).toEqual([]);
  await expect(page.getByRole('switch', { name: '开机自启' })).not.toBeChecked();
  await expect(page.getByText('缩放', { exact: true })).toHaveCount(0);
  await expect(page.locator('#status-text')).toHaveText('运行中');
  await expect(page.locator('#version')).toHaveText('v0.15.0');
  await expect(page.locator('#uptime')).toHaveCount(0);
  await expect(page.locator('#autostart-status')).toHaveCSS('clip-path', 'inset(50%)');
  await page.screenshot({ path: info.outputPath('tray.png'), omitBackground: true });
  await info.attach('measured-size', { body: `${natural}\n${JSON.stringify(geometry)}`, contentType: 'text/plain' });
});

test('hover, focus and pointer movement never change menu geometry or request native resize', async ({ page }, info) => {
  await openTray(page, info.project.name);
  await page.mouse.move(1, 1);
  const snapshot = () => page.evaluate(() => ({
    height: document.querySelector('.tray-wrapper').getBoundingClientRect().height,
    sizes: window.__trayActions.filter(value => value.startsWith('resize-')),
  }));
  const before = await snapshot();
  for (const selector of ['#action-show', '#action-browser', '#action-copy', '#action-restart', '#action-config-dir', '.startup-row', '#action-quit']) {
    await page.locator(selector).hover();
    await page.evaluate(() => window.__measureTray());
    expect(await snapshot(), `hover ${selector}`).toEqual(before);
  }
  await page.locator('#action-show').focus();
  await page.keyboard.press('Tab');
  await page.evaluate(() => window.__measureTray());
  expect(await snapshot(), 'keyboard focus').toEqual(before);
  await page.mouse.move(1, 1);
  await page.evaluate(() => window.__measureTray());
  expect(await snapshot(), 'pointer outside').toEqual(before);
});

// 240, not 280: the trimmed menu now fits inside its former small-work-area
// height, and a case that no longer overflows proves nothing about scrolling.
test('small work areas scroll only the card and keep Quit reachable', async ({ page }, info) => {
  await openTray(page, info.project.name, 240);
  const card = page.locator('.tray-card');
  expect(await card.evaluate(node => node.scrollHeight > node.clientHeight)).toBe(true);
  expect(await page.evaluate(() => document.documentElement.scrollHeight)).toBeLessThanOrEqual(240);
  await page.getByRole('button', { name: '退出', exact: true }).scrollIntoViewIfNeeded();
  const rect = await page.getByRole('button', { name: '退出', exact: true }).boundingBox();
  expect(rect.y + rect.height).toBeLessThanOrEqual(240);
  await page.getByRole('button', { name: '退出', exact: true }).click();
  await expect.poll(() => page.evaluate(() => window.__trayActions.includes('quit'))).toBe(true);
});

test('real switch clicks and keyboard activation wait for native state without double toggles', async ({ page }, info) => {
  await openTray(page, info.project.name);
  const control = page.getByRole('switch', { name: '开机自启' });
  await control.click();
  await expect(control).toBeChecked();
  await control.click();
  await expect(control).toBeChecked();
  expect(await page.evaluate(() => window.__trayActions.filter(value => value === 'autostart-toggle').length)).toBe(1);
  await page.waitForTimeout(550);
  await control.focus();
  await page.keyboard.press('Space');
  await expect(control).not.toBeChecked();
  expect(await page.evaluate(() => window.__trayActions.filter(value => value === 'autostart-toggle').length)).toBe(2);
  await page.keyboard.press('Escape');
  expect(await page.evaluate(() => window.__trayActions.at(-1))).toBe('dismiss');
});
