import { PNG } from 'pngjs';

// Coordinates are CSS pixels at the fixed 1440 × 1000 capture viewport.
// Keep the same user intent on both releases. Add a scene for new nested UI.
const editor = { x: 252, y: 39, width: 1000, height: 920 };
const tools = { x: 0, y: 0, width: 1000, height: 650 };

// Freeze presentation time so frames from short actions can be captured on a busy runner.
async function captureArenaActions(context, shot) {
  const page = await context.newPage();
  try {
    await page.goto('https://sim-gui.com/?guest=1');
    await page.waitForFunction(() => document.querySelector('#loading')?.hidden);
    await page.clock.install();
    await page.clock.pauseAt(new Date(Date.now() + 1500));
    const advance = ms => page.clock.runFor(ms);
    async function click(x,y) {
      await page.mouse.move(x,y);
      await advance(48);
      await page.mouse.down();
      await advance(48);
      await page.mouse.up();
      await advance(48);
    }
    const clip = {x:244,y:84,width:972,height:882};
    await click(330,978);
    await click(423,978);
    await click(1280,187);
    await advance(205);
    await shot('spell-first-person','Arena · cast Echo Strike',{clip},page);
    await click(292,11);
    await click(244,11);
    await advance(400);
    await click(1280,187);
    // Simulate a late animation frame that crosses a full combat second.
    await page.clock.fastForward(650);
    await advance(32);
    await shot('running-cast-clock','Combat clock during Echo Strike',
      {clip:{x:755,y:50,width:678,height:730}},page);
    await click(292,11);
    await click(269,978);
    await click(1280,187);
    await advance(205);
    await shot('spell-original','Arena · cast in original view',{clip},page);
    await click(193,69);
    await click(405,118);
    await page.keyboard.type('Vill');
    await advance(100);
    await click(367,163);
    await click(848,57);
    await click(292,11);
    await click(330,978);
    await click(423,978);
    // At the opening distance Vill shoots while Volfango closes. Sample after
    // character travel has settled and compare just the foreground equipment.
    const hands = {x:350,y:735,width:720,height:185};
    for (let tick = 0; tick < 25; tick++) {
      await click(355,11);
      await advance(290);
      const first = PNG.sync.read(await page.screenshot({clip:hands})).data;
      await advance(100);
      const second = PNG.sync.read(await page.screenshot({clip:hands})).data;
      let changed = 0;
      for (let i = 0; i < first.length; i += 4) {
        if (Math.abs(first[i]-second[i]) > 18) changed++;
      }
      if (changed > 100) {
        await shot('bow-draw','Arena · draw the recurve bow',{clip},page);
        await click(269,978);
        await advance(150);
        await shot('bow-flight','Arena · arrow in flight',{clip},page);
        return;
      }
      await advance(1000);
    }
    throw Error('Vill did not draw his bow during the capture.');
  } finally {
    await page.clock.resume();
    await page.close();
  }
}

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
  async function captureStoneskin() {
    await page.waitForFunction(() => !JSON.parse(window.hackmasterCloud.snapshot(0)).busy, null, {timeout: 6000});
    await page.route('**/api/roster/own', async route => {
      const document = await page.evaluate(() => window.uiReleaseCharacter);
      Object.assign(document.player, {
        name: 'Ward caster', armor_id: 'None', shield_id: 'None', talents: [], called_shot: false,
        magic: {known_spells: ['stoneskin'], spell_parameters: {
          stoneskin_hits: 1, stoneskin_dr: 2, stoneskin_duration: 1,
        }},
      });
      await route.fulfill({json: {id: 'own', name: 'Ward caster', is_owner: 1, can_edit: 1, version: 1, document}});
    }, {times: 1});
    await page.evaluate(() => window.hackmasterCloud.action(0, 'load', 'own'));
    await page.waitForFunction(() => window.uiReleaseCharacter?.player.name === 'Ward caster', null, {timeout: 6000});
    await wait(400);
    await click(editor.x+338, editor.y+49);
    await page.waitForFunction(() => window.uiReleaseCharacter.player.magic.spell_ai?.stoneskin === 'at_fight_start',
      null, {timeout: 4000});
    await capture('stoneskin', 'Stoneskin · empowerments',
      {x:editor.x, y:editor.y+180, width:615, height:410});
    await click(292,11);
    for (let tick = 0; tick < 10; tick++) await click(355,11);
    await capture('stoneskin-active', 'Stoneskin · active protection',
      {x:1216, y:23, width:224, height:320});

    // Locate the gray Use once selector below the wrapped spell description.
    const x = editor.x+84, y = editor.y+230;
    const {data} = PNG.sync.read(await page.screenshot({clip:{x,y,width:1,height:220}}));
    let run = 0;
    for (let i = 0; i < data.length; i += 4) {
      run = Math.abs(data[i]-60) <= 2 && data[i] === data[i+1] && data[i] === data[i+2] ? run+1 : 0;
      if (run < 12) continue;
      const top = y + i/4 - run + 1;
      const panel = {x:editor.x, y:top-78, width:615, height:250};
      await click(x, top+9);
      await capture('stoneskin-modes', 'Stoneskin · casting choices', panel);
      // The older three-item menu closes on this click and keeps Use once.
      await click(x, top+96);
      await capture('stoneskin-opening', 'Stoneskin · active at the beginning of the fight', panel);
      await click(292,11);
      await capture('stoneskin-start', 'Stoneskin · protection at second zero',
        {x:1216, y:23, width:224, height:320});
      return;
    }
    throw Error('Could not locate the Stoneskin casting selector.');
  }
  async function openSimulator() {
    await page.goto('https://sim-gui.com/');
    await page.waitForFunction(() => document.querySelector('#loading')?.hidden &&
      window.uiReleaseCharacter && JSON.parse(window.hackmasterCloud.snapshot(0)).characters.length === 2);
  }
  await openSimulator();
  await capture('simulator', 'Simulator');
  // Use the same halberd fighter on the previous release, which lacks this style.
  try {
    await page.route('**/api/roster/own', async route => {
      const document = await page.evaluate(() => window.uiReleaseCharacter);
      Object.assign(document.player, {
        name: 'Halberd guard', weapon_id: 'Halberd', shield_id: 'None', two_hand_grip: true,
        offhand_weapon_id: null, ranged_weapon_setup: null, called_shot: false, npc_preset: null,
        talents: [{id: 'twin_vigil', rank: 1}], default_weapon_style_ids: ['twin_vigil'],
        proficiencies: ['Halberd'], tactical_policy: {enabled: false, rules: []},
      });
      await route.fulfill({json: {id: 'own', name: 'Halberd guard', is_owner: 1, can_edit: 1, version: 1, document}});
    }, {times: 1});
    await page.evaluate(() => window.hackmasterCloud.action(0, 'load', 'own'));
    await page.waitForFunction(() => window.uiReleaseCharacter?.player.name === 'Halberd guard', null, {timeout: 5000});
    await wait(400);
    const tab = x => click(editor.x+x, editor.y+49);
    await tab(148);
    await capture('twin-vigil-style', 'Twin Vigil · weapon style', {x:editor.x, y:editor.y+60, width:615, height:245});
    await tab(393);
    await capture('twin-vigil-defense', 'Twin Vigil · melee defense', editor);
    await tab(288);
    await capture('twin-vigil-learned', 'Twin Vigil · learned talent', editor);
    await tab(445);
    await click(editor.x+32, editor.y+79);
    await capture('twin-vigil-macro', 'Twin Vigil · both defense rolls',
      {x:editor.x, y:editor.y+93, width:615, height:195});
    await click(292,11);
    for (let i = 0; i < 20; i++) await click(355,11);
    await capture('twin-vigil-log', 'Twin Vigil · combat log', {x:1216, y:23, width:224, height:970});
  } catch (error) {
    console.warn('::warning::Twin Vigil capture: '+error.message);
  }
  await openSimulator();
  // Isolate spell comparisons from other editor scenes and restore the default fighters.
  try {
    await captureStoneskin();
  } catch (error) {
    console.warn('::warning::Stoneskin capture: '+error.message);
  }
  await openSimulator();
  // On older releases the same panel shows the original side view for both captures.
  const arena = { x: 240, y: 23, width: 970, height: 972 };
  await click(330, 978);
  await capture('arena-first-person', 'Arena · first person', arena);
  await click(423, 978);
  await capture('arena-other-fighter', 'Arena · other fighter’s view', arena);
  await click(269, 978);
  try {
    await captureArenaActions(page.context(),shot);
  } catch (error) {
    console.warn('::warning::Arena action capture: '+error.message);
  }
  await page.bringToFront();
  await click(193, 69);
  await capture('core', 'Core', editor);
  await selectTab(editor.x+393, editor.y+49, 'Derived');
  await page.mouse.move(editor.x+184, editor.y+279);
  await wait(750);
  await capture('damage-modifiers', 'Damage bonus · contributing modifiers',
    {x:editor.x+135,y:editor.y+255,width:480,height:315}, true);
  await selectTab(editor.x+24, editor.y+49, 'Core');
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
    if (title === 'Talents') {
      // The previous release has no search box and already shows all learned talents.
      const searchX = editor.x + 180;
      let searchY;
      for (let y = editor.y + 107; y <= editor.y + 164; y += 5) {
        await page.mouse.move(searchX, y);
        await wait(50);
        if (await page.evaluate(() => document.body.style.cursor === 'text')) {
          searchY = y;
          break;
        }
      }
      if (searchY !== undefined) {
        await click(searchX, searchY);
        await page.keyboard.type('dodge');
      }
      await capture('talent-search', 'Talents · search for Dodge', editor);
      if (searchY !== undefined) {
        await page.keyboard.press('Control+a');
        await page.keyboard.type('Rose of Arach');
      }
      await capture('rose-of-arach', 'Talents · Rose of Arach', editor);
      if (searchY !== undefined) {
        await page.keyboard.press('Control+a');
        await page.keyboard.type('Twin Vigil');
        await capture('twin-vigil-talent', 'Talents · Twin Vigil', editor);
        await page.keyboard.press('Control+a');
        await page.keyboard.press('Backspace');
        await click(editor.x + 16, editor.y + 79);
      }
      await capture('current-talents', 'Talents · expanded current talents', editor);
    }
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
  await capture('npc-quality','NPC · ability quality badge',editor,npc);
  if (npc) await click(265,423);
  await capture('npc-growth','NPC · separate ability progression',editor);
  const abilityMenus = {x: editor.x, y: editor.y+337, width: 325, height: 325};
  if (npc) await click(editor.x+195, editor.y+360);
  await capture('npc-starting-archetypes', 'NPC · starting ability archetypes', abilityMenus);
  await page.keyboard.press('Escape');
  if (npc) await click(editor.x+219, editor.y+409);
  await capture('npc-growth-archetypes', 'NPC · level gain archetypes', abilityMenus);
  await page.keyboard.press('Escape');
  if (npc) await click(403,603);
  await capture('npc-advancement','NPC · AP archetypes',editor);
  await page.keyboard.press('Escape');
  if (npc) await click(695,578);
  await capture('npc-mastery','NPC · weapon skill',editor);
  await page.keyboard.press('Escape');
  if (npc) {
    // The loaded character already owns talents. Advance it to give the new purchase a budget.
    await click(editor.x+111, editor.y+164);
    await click(editor.x+250, editor.y+164);
  }
  await capture('npc-talent-spending', 'NPC · spend talent points',
    {x:editor.x, y:editor.y+110, width:615, height:225});
  await page.goto('https://sim-gui.com/?guest=0');
  await page.waitForFunction(() => document.querySelector('#loading')?.hidden && window.uiReleaseCharacter);
  await page.route('**/api/roster/own', async route => {
    const document = await page.evaluate(() => window.uiReleaseCharacter);
    Object.assign(document.player, {
      name: 'Impaler', weapon_id: 'Lance', offhand_weapon_id: null, ranged_weapon_setup: null,
      npc_preset: null, talents: [{id: 'kanian_impaler', rank: 1}], proficiencies: ['Lance'],
      default_weapon_style_ids: ['kanian_impaler'],
    });
    await route.fulfill({json: {id: 'own', name: 'Impaler', is_owner: 1, can_edit: 1, version: 1, document}});
  });
  await page.evaluate(() => window.hackmasterCloud.action(0, 'load', 'own'));
  await page.waitForFunction(() => window.uiReleaseCharacter?.player.name === 'Impaler');
  // The cloud document can arrive before the editor has drawn its first frame.
  await page.waitForFunction(() => document.querySelector('#loading')?.hidden);
  await page.waitForFunction(() => new Promise(resolve =>
    requestAnimationFrame(() => requestAnimationFrame(() => resolve(true)))));
  for (let attempt = 1; ; attempt++) {
    await click(193, 69);
    if (await activateTab(editor.x+148, editor.y+49)) break;
    if (attempt === 3) throw Error('Could not open the Impaler combat maneuvers tab.');
    await wait(400);
  }
  const styleClip = {x: editor.x, y: editor.y+60, width: 520, height: 245};
  const hasLaunch = await page.evaluate(() => 'impaler_direction' in window.uiReleaseCharacter.player);
  if (hasLaunch) await click(editor.x+260, editor.y+136);
  await capture('impaler-launch', 'Kanian Impaler · launch direction', styleClip);
  if (hasLaunch) await page.keyboard.press('Escape');
  await primary(legacy?395:288, 'Talents');
  await click(editor.x+215, editor.y+210);
  await page.mouse.move(editor.x+350, editor.y+450);
  await page.mouse.wheel(0, 12000);
  await wait(600);
  await capture('impaler-talent', 'Kanian Impaler · talent', {x:editor.x, y:editor.y+410, width:615, height:190});
  await primary(legacy?503:393, 'Derived');
  await capture('impaler-distance', 'Kanian Impaler · knock-back distance', {x:editor.x, y:editor.y+395, width:615, height:90});

  await page.route('**/api/roster/party', async route => {
    const document = await page.evaluate(() => window.uiReleaseCharacter);
    Object.assign(document.player, {
      name: 'Archer', weapon_id: 'Longbow', weapon_material_tier: 5, projectile_material_tier: 5,
      offhand_weapon_id: null, ranged_weapon_setup: null, talents: [], default_weapon_style_ids: [],
      proficiencies: ['Longbow'],
    });
    await route.fulfill({json: {id: 'party', name: 'Archer', is_owner: 0, can_edit: 0, version: 1, document}});
  });
  await page.evaluate(() => window.hackmasterCloud.action(0, 'load', 'party'));
  await page.waitForFunction(() => {
    const player = window.uiReleaseCharacter?.player;
    return player?.name === 'Archer' && player.weapon_id === 'Longbow' &&
      player.weapon_material_tier === 5 && player.projectile_material_tier === 5;
  });
  await primary(legacy?503:393, 'Derived');
  await capture('bow-material-damage', '+5 longbow and arrow · sheet damage',
    {x:editor.x, y:editor.y+225, width:400, height:85});
  if (legacy) await primary(238, 'Macros');
  else {
    await primary(445, 'Tools');
    await secondary(32, 'Macros');
  }
  await capture('bow-material-macro', '+5 longbow and arrow · Roll20 macro',
    {x:editor.x, y:editor.y+93, width:615, height:135});

  await page.route('**/api/roster/own', async route => {
    const document = await page.evaluate(() => window.uiReleaseCharacter);
    Object.assign(document.player, {
      name: 'Shield bearer', weapon_id: 'Longsword', shield_id: 'Large metallic shield',
      offhand_weapon_id: null, ranged_weapon_setup: null, two_hand_grip: false,
      talents: [], default_weapon_style_ids: [], proficiencies: ['Longsword', 'Shields'],
    });
    await route.fulfill({json: {id: 'own', name: 'Shield bearer', is_owner: 1, can_edit: 1, version: 1, document}});
  });
  await page.evaluate(() => window.hackmasterCloud.action(0, 'load', 'own'));
  await page.waitForFunction(() => window.uiReleaseCharacter?.player.name === 'Shield bearer');
  await primary(legacy?503:393, 'Derived');
  await capture('shield-dr', 'Derived · shield DR', {x:editor.x, y:editor.y+325, width:360, height:155});

  // The default opponent, Volfango Drakos, has Deceptive Defender.
  await page.route('**/api/roster/own', async route => {
    const document = await page.evaluate(() => window.uiReleaseCharacter);
    Object.assign(document.player, {
      name: 'Precision fighter', called_shot: true, talents: [{id: 'precision_combatant', rank: 1}],
      tactical_policy: {enabled: false, rules: []},
    });
    await route.fulfill({json: {id: 'own', name: 'Precision fighter', is_owner: 1, can_edit: 1, version: 1, document}});
  });
  await page.evaluate(() => window.hackmasterCloud.action(0, 'load', 'own'));
  await page.waitForFunction(() => window.uiReleaseCharacter?.player.name === 'Precision fighter');
  await primary(148, 'Combat maneuvers');
  await capture('called-shot-maneuver', 'Called shot · Precision Combatant vs Deceptive Defender', editor);
  await primary(legacy?503:393, 'Derived');
  await capture('called-shot-derived', 'Derived · called-shot delay and armor threshold', editor);

  await page.goto('https://feature.sim-gui.com/');
  await page.locator('#request-submit:enabled').waitFor();
  await capture('requests', 'Feature requests');
}
