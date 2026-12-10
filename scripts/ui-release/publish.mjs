import { chromium } from 'playwright-core';
import { PNG } from 'pngjs';
import { mkdir, readFile, writeFile, copyFile } from 'node:fs/promises';
import path from 'node:path';
import { captureScenes } from './scenes.mjs';

const [previous, candidate, destination] = process.argv.slice(2);
if (!previous || !candidate || !destination) throw Error('Expected previous site (directory or HTTPS URL), candidate directory, report directory');
const roster = [
  {id:'own', name:'Emerald', version:1, is_owner:1, can_edit:1},
  {id:'party', name:'Sapphire', version:1, is_owner:0, can_edit:0},
];
const mime = {'.html':'text/html', '.js':'text/javascript', '.wasm':'application/wasm', '.css':'text/css', '.png':'image/png', '.ico':'image/x-icon', '.json':'application/json'};

async function capture(browser, source) {
  const context = await browser.newContext({viewport:{width:1440,height:1000}, deviceScaleFactor:1,
    colorScheme:'dark', reducedMotion:'reduce', serviceWorkers:'block', locale:'en-US', timezoneId:'UTC'});
  try {
    const page = await context.newPage();
    const images = new Map();
    await page.addInitScript(() => {
      let cloud;
      Object.defineProperty(window, 'hackmasterCloud', {
        get: () => cloud,
        set(bridge) {
          cloud = bridge;
          const publish = bridge.publish;
          bridge.publish = function(slot, json) {
            if (slot === 0) window.uiReleaseCharacter = JSON.parse(json);
            return publish.call(this, slot, json);
          };
        },
      });
    });
    await context.route('**/*', async route => {
      const url = new URL(route.request().url());
      if (!['sim-gui.com','feature.sim-gui.com'].includes(url.hostname) || route.request().method() !== 'GET') return route.abort();
      const key = url.pathname;
      if (key === '/api/request-challenge') return route.fulfill({json:{challenge:'visual-fixture'}});
      if (key === '/api/session') return route.fulfill({json:{user:{id:'fixture',email:'sample@example.test',admin:false}}});
      if (['/api/characters','/api/roster','/guest/characters'].includes(key)) return route.fulfill({json:roster});
      if (key.startsWith('/api/') || key.startsWith('/guest/')) {
        const member = roster.find(row => ['/api/roster/','/api/characters/','/guest/characters/'].some(prefix => key === prefix + row.id));
        if (!member) return route.fulfill({status:404,body:'Unknown fixture'});
        const document = await page.evaluate(() => window.uiReleaseCharacter);
        document.player.name = member.name;
        return route.fulfill({json:{...member,document}});
      }
      const asset = key === '/' ? 'index.html' : key.slice(1);
      const contentType = mime[path.extname(asset)];
      if (!contentType || asset.includes('..') || asset.startsWith('_')) return route.abort();
      try {
        let body;
        if (source.startsWith('https://')) {
          const response = await fetch(new URL(asset, source), {signal:AbortSignal.timeout(30000)});
          if (!response.ok) return route.fulfill({status:response.status});
          body = Buffer.from(await response.arrayBuffer());
        } else {
          body = await readFile(path.join(source, asset));
        }
        if (asset === 'index.html' && !body.includes('name="hackmaster-cloud"')) {
          body = Buffer.from(body.toString().replace('<head>', '<head><meta name="hackmaster-cloud" content="production">'));
        }
        return route.fulfill({body,contentType});
      } catch (err) {
        console.error('Could not read release asset', asset, err.message);
        return route.abort();
      }
    });
    const captureFrame = async (key, title, options, sourcePage = page) => {
      if (images.has(key)) throw Error('Duplicate capture key ' + key);
      images.set(key, {title, png:await sourcePage.screenshot(options)});
    };
    try {
      await captureScenes(page,captureFrame);
    } catch (error) {
      if (!images.size) throw error;
      console.warn('::warning::Partial UI comparison after '+images.size+' scenes: '+error.message);
    }
    return images;
  } finally { await context.close(); }
}

// Frame the actual change with enough surrounding UI to identify the control.
function changeArea(a, b) {
  const {width,height} = a;
  if (b.width !== width || b.height !== height) throw Error('Screenshot dimensions differ');
  let left=width, top=height, right=-1, bottom=-1;
  for (let y=0; y<height; y++) for (let x=0; x<width; x++) {
    const i=(y*width+x)*4;
    if (Math.abs(a.data[i]-b.data[i]) < 8 && Math.abs(a.data[i+1]-b.data[i+1]) < 8 &&
        Math.abs(a.data[i+2]-b.data[i+2]) < 8) continue;
    left=Math.min(left,x); right=Math.max(right,x); top=Math.min(top,y); bottom=Math.max(bottom,y);
  }
  if (right < 0) return null;
  const w=Math.min(width,Math.max(480,right-left+121)), h=Math.min(height,Math.max(200,bottom-top+101));
  return {x:Math.max(0,Math.min(width-w,Math.floor((left+right-w)/2))),
    y:Math.max(0,Math.min(height-h,Math.floor((top+bottom-h)/2))),width:w,height:h};
}
async function writePair(key, title, a, b, area) {
  for (const [side, input] of [['before',a],['after',b]]) {
    const output = new PNG({width:area.width,height:area.height});
    PNG.bitblt(input, output, area.x, area.y, area.width, area.height, 0, 0);
    await writeFile(path.join(destination,key+'-'+side+'.png'),PNG.sync.write(output));
  }
  return {key,title,width:area.width,height:area.height};
}

await mkdir(destination,{recursive:true});
const browser = await chromium.launch({channel:'chrome',headless:true,args:['--enable-unsafe-swiftshader','--use-angle=swiftshader']});
try {
  const [before,after] = await Promise.all([capture(browser,previous),capture(browser,candidate)]);
  const views = [];
  for (const [key, {title,png}] of after) {
    if (!before.has(key)) continue;
    const a = PNG.sync.read(before.get(key).png), b = PNG.sync.read(png);
    const area = changeArea(a,b);
    if (area) views.push(await writePair(key,title,a,b,area));
  }
  const changed = views.length;
  if (!changed) {
    const a=PNG.sync.read(before.get('simulator').png), b=PNG.sync.read(after.get('simulator').png);
    views.push(await writePair('simulator','Simulator',a,b,{x:0,y:0,width:a.width,height:a.height}));
  }
  const report = {revision:process.env.GITHUB_SHA || '', captured:[...after.keys()].filter(key => before.has(key)).length, changed, views};
  if (/^https:\/\/[a-z0-9]+\.hackmaster-sim\.pages\.dev\/?$/.test(previous)) {
    const metadata = await fetch(new URL('changes/report.json',previous), {signal:AbortSignal.timeout(15000)});
    if (metadata.ok && metadata.headers.get('content-type')?.includes('application/json')) {
      const prior = await metadata.json();
      if (Array.isArray(prior.views)) report.previousReport = new URL('changes/',previous).href;
    }
  }
  await writeFile(path.join(destination,'report.json'),JSON.stringify(report));
  await copyFile(new URL('./viewer.html',import.meta.url),path.join(destination,'index.html'));
  console.log(changed+' of '+report.captured+' views changed:',views.map(view=>view.title).join(', '));
} finally { await browser.close(); }
