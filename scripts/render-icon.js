// assets/icon.svg を assets/icon-<size>.png に書き出す（Playwright の Chromium を使う）。
// 使い方: node scripts/render-icon.js   （リポジトリの一番上で実行）
const { chromium } = require('playwright');
const fs = require('fs');

(async () => {
  const svg = fs.readFileSync('assets/icon.svg', 'utf8');
  const browser = await chromium.launch();
  for (const size of [256]) {
    const page = await browser.newPage({ viewport: { width: size, height: size } });
    const scaled = svg.replace('width="256" height="256"', `width="${size}" height="${size}"`);
    await page.setContent(`<html><body style="margin:0;background:transparent">${scaled}</body></html>`);
    await page.screenshot({ path: `assets/icon-${size}.png`, omitBackground: true, clip: { x: 0, y: 0, width: size, height: size } });
  }
  await browser.close();
})();
