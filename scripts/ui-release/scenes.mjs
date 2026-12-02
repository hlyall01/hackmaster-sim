import { PNG } from 'pngjs';

// Coordinates are CSS pixels at the fixed 1440 × 1000 capture viewport.
// Keep the same user intent on both releases. Add a scene for new nested UI.
const editor = { x: 252, y: 39, width: 1000, height: 920 };
const tools = { x: 0, y: 0, width: 1000, height: 650 };

export async function captureScenes(page, shot) {
  const wait = ms => page.waitForTimeout(ms);
  async function click(x, y) {
    await page.mouse.move(x, y);
    await wait(80);
    await page.mouse.down();
    await wait(40);
    await page.mouse.up();
    await wait(90);
  }
  async function capture(key, title, clip, hover = false) {
    if (!hover) await page.mouse.move(1438, 998);
    await wait(320);
    await shot(key, title, { clip, animations: 'disabled', caret: 'hide' });
  }
  async function selectTab(x, y, title) {
    await click(x, y);
    await page.mouse.move(1438,998);
    await wait(100);
    const {data} = PNG.sync.read(await page.screenshot({clip:{x:x-4,y:y-6,width:9,height:13}}));
    for (let i=0; i<data.length; i+=4) {
      if (data[i] === 0 && data[i+1] === 92 && data[i+2] === 128) return;
    }
    throw Error('Could not select the '+title+' tab. Check its capture coordinates.');
  }
  await page.goto('https://sim-gui.com/');
  await page.waitForFunction(() => document.querySelector('#loading')?.hidden &&
    window.uiReleaseCharacter && JSON.parse(window.hackmasterCloud.snapshot(0)).characters.length === 2);
  await capture('simulator', 'Simulator');
  await click(193, 69);
  await capture('core', 'Core', editor);
  await click(editor.x + 170, editor.y + 79);
  await capture('presets', 'Fighter presets', editor);
  await page.keyboard.press('Escape');
  await click(editor.x + 28, editor.y + 100);
  await capture('online', 'Online menu', editor);
  await page.keyboard.press('Escape');
  for (const [id, title] of [['own', 'Owned character'], ['party', 'Party member']]) {
    await page.evaluate(id => window.hackmasterCloud.action(0, 'load', id), id);
    await page.waitForFunction(id => JSON.parse(window.hackmasterCloud.snapshot(0)).loaded_id === id, id);
    await capture(id, title, editor);
  }
  for (const [title, x] of [['Gear',65], ['Combat maneuvers',148], ['Macros',238],
      ['Tactics',292], ['Stats',344], ['Talents',395], ['Spells',445], ['Derived',503], ['DPS Test',551]]) {
    await selectTab(editor.x+x,editor.y+49,title);
    await capture(title.toLowerCase().replaceAll(' ', '-'), title, editor);
  }
  await selectTab(editor.x + 110, editor.y + 79, 'Damage Rolls');
  await capture('damage', 'Damage Rolls', editor);
  await selectTab(120,11,'Detailed stats');
  await capture('detailed-stats', 'Detailed stats', {x: 0, y: 0, width: 1440, height: 960});
  await selectTab(188,11,'Tools');
  await capture('wounds', 'Wound Healing', tools);
  await selectTab(150,40,'Essence Wounds');
  await capture('essence', 'Essence Wounds', tools);
  await selectTab(265,40,'Ego Generation');
  await capture('ego', 'Ego Generation', tools);
  await page.goto('https://sim-gui.com/?guest=1');
  await page.waitForFunction(() => document.querySelector('#loading')?.hidden && window.uiReleaseCharacter);
  await click(193, 69);
  await capture('guest', 'Guest character editor', editor);
  await page.goto('https://feature.sim-gui.com/');
  await page.locator('#request-submit:enabled').waitFor();
  await capture('requests', 'Feature requests');
}
