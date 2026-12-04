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
  async function activateTab(x, y) {
    await click(x, y);
    await page.mouse.move(1438,998);
    await wait(100);
    const {data} = PNG.sync.read(await page.screenshot({clip:{x:x-4,y:y-6,width:9,height:13}}));
    for (let i=0; i<data.length; i+=4) {
      if (data[i] === 0 && data[i+1] === 92 && data[i+2] === 128) return true;
    }
    return false;
  }
  async function selectTab(x, y, title) {
    if (!await activateTab(x, y)) throw Error('Could not select the '+title+' tab. Check its capture coordinates.');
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
  // The previous release had Macros and Tactics in the main row. Probe its Tools
  // button so rollbacks and comparisons across the layout change use the right row.
  const legacy = await activateTab(editor.x+551,editor.y+49);
  const primary = (x,title) => selectTab(editor.x+x,editor.y+49,title);
  const secondary = (x,title) => selectTab(editor.x+x,editor.y+79,title);
  for (const [title, x] of [['Gear',65], ['Combat maneuvers',148], ['Misc',legacy?344:237],
      ['Talents',legacy?395:288], ['Spells',legacy?445:338], ['Derived',legacy?503:393]]) {
    await primary(x,title);
    await capture(title.toLowerCase().replaceAll(' ', '-'), title, editor);
    if (title === 'Misc') {
      await page.mouse.move(editor.x+225,editor.y+350);
      await page.mouse.wheel(0,4000);
      await wait(400);
      await capture('misc-modifiers','Misc · roll modifiers',editor);
    }
  }
  if (!legacy) await primary(445,'Tools');
  for (const [title, nestedX, oldX] of [['Macros',32,238], ['Tactics',87,292], ['DPS Test',145,551]]) {
    if (legacy) await primary(oldX,title);
    else await secondary(nestedX,title);
    await capture(title.toLowerCase().replaceAll(' ','-'),title,editor);
  }
  await secondary(legacy?110:215,'Damage Plot');
  await capture('damage','Damage Plot',editor);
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
  // Loading and detaching the fixture opens the editor with Fighter preset set to None.
  await page.evaluate(() => window.hackmasterCloud.action(0, 'load', 'party'));
  await page.waitForFunction(() => JSON.parse(window.hackmasterCloud.snapshot(0)).loaded_id === 'party');
  await page.evaluate(() => window.hackmasterCloud.action(0, 'detach', ''));
  await page.waitForFunction(() => !JSON.parse(window.hackmasterCloud.snapshot(0)).loaded_id);
  await wait(400);
  await click(530,118);
  const npc = await page.evaluate(() => !!window.uiReleaseCharacter?.player.progression.initiative_die);
  // Older releases show the equivalent blank fighter for these new controls.
  await page.keyboard.press('Escape');
  await capture('npc-mode','NPC Mode',editor);
  if (npc) {
    await click(492,399);
    await click(492,399);
    await page.mouse.move(492,399);
    await wait(700);
  }
  await capture('npc-quality','NPC · Heroic quality',editor,npc);
  if (npc) await click(265,423);
  await capture('npc-growth','NPC · separate ability progression',editor);
  if (npc) await click(403,603);
  await capture('npc-advancement','NPC · AP archetypes',editor);
  await page.keyboard.press('Escape');
  if (npc) await click(695,578);
  await capture('npc-mastery','NPC · weapon skill',editor);
  await page.goto('https://feature.sim-gui.com/');
  await page.locator('#request-submit:enabled').waitFor();
  await capture('requests', 'Feature requests');
}
