// Echtes HiGHS im echten Fenster: node tests/highs.mjs <programm> <mittagsband-cli> <ausgabeordner> --download-erlaubt [schülerzahl]
// Lädt HiGHS über die Oberfläche in einen temporären Ordner, verteilt, misst die Dauer und bricht eine Verteilung ab.
import {open} from './webdriver.mjs';
import {execFileSync} from 'node:child_process';
import fs from 'node:fs'; import os from 'node:os'; import path from 'node:path';
const [binary,cli,out,consent,count='200']=process.argv.slice(2); if(consent!=='--download-erlaubt')throw Error('Ohne --download-erlaubt wird nichts geladen.'); fs.mkdirSync(out,{recursive:true});
let bad=0; const check=(label,ok,extra='')=>{ if(!ok)bad++; console.log((ok?'OK    ':'FEHLER')+' '+label+(extra===''?'':` (${extra})`)) };
const root=fs.mkdtempSync(path.join(os.tmpdir(),'mittagsband-highs-')), dir=path.join(root,'planung'), example=path.join(import.meta.dirname,'../../../examples/planning.json');
const press=act=>a.run(`document.querySelector('[data-act="${act}"]').click()`), main=()=>a.run(`return document.querySelector('#main').innerText`), linux=process.platform==='linux';
let a; const session=async(args,action)=>{ a=await open(binary,args); try{ await action() }finally{ await a.close(); a=null } };
try{
  for(const args of [['init'],['import','--input',example,'--strict']])execFileSync(cli,['--data-dir',dir,...args],{stdio:'ignore'});
  await session(['--data-dir',dir],async()=>{ await a.until(`document.querySelector('.steps')`,'Start'); await a.run(`document.querySelector('.steps [data-v="4"]').click()`); await a.shot(out+'/h1-fehlt.png');
    await press('install'); await a.until(`document.querySelector('#ask').open`,'Rückfrage'); await a.shot(out+'/h2-zustimmung.png'); await a.run(`document.querySelector('#ask [data-r="1"]').click()`); await a.until(`U.busy==='install'`,'Download läuft'); await a.shot(out+'/h3-laedt.png').catch(()=>{});
    await a.until(`!U.busy`,'Installation',90000); check('HiGHS installiert, Verteilen frei',await a.run(`return START.solver.state==='ready'&&!document.querySelector('[data-act=run]').disabled&&document.activeElement.dataset.act==='run'`),(await main()).includes('HiGHS')?'Hinweis steht noch da':''); await a.shot(out+'/h4-bereit.png');
    await press('run'); await a.until(`!U.busy&&U.step===5`,'verteilt',70000); check('Nachweislich beste Verteilung',await a.run(`return P().result.optimal`)); check('Kein Hinweis auf mögliche Verbesserung',!(await main()).includes('Vielleicht geht es noch besser')); await a.shot(out+'/h5-listen.png') });
  await session(['--data-dir',dir],async()=>{ await a.until(`document.querySelector('.steps')`,'Neustart'); check('Nach dem Neustart ohne Download bereit',await a.run(`return START.solver.state==='ready'`)) });
  const find=d=>fs.readdirSync(d,{withFileTypes:true}).flatMap(e=>e.isDirectory()?find(path.join(d,e.name)):/^highs(\.exe)?$/.test(e.name)?[path.join(d,e.name)]:[]), solver=find(dir)[0];
  await session(['--beispiele',count,'--solver',solver],async()=>{ await a.until(`document.querySelector('.steps')`,'Beispiele'); await a.run(`document.querySelector('.steps [data-v="4"]').click()`);
    let t=Date.now(); await press('run'); await a.until(`!U.busy&&U.step===5`,'verteilt',90000); const r=await a.run(`const r=P().result;return {optimal:r.optimal,zeitlimit:r.timed_out,ohneErfuelltenWunsch:Object.keys(P().wishes).filter(k=>hasW(P(),k)&&!Object.values(r.assign[k]).some(x=>x[1])).length}`); check(count+' Schüler verteilt',r.optimal||r.zeitlimit,`${((Date.now()-t)/1000).toFixed(1)} s, ${JSON.stringify(r)}`); await a.shot(out+'/h6-beispiele.png') });
  /* Genau dieses Programm am Pfad erkennen; außerhalb von Linux lässt sich der Prozess hier nicht nachweisen. */
  const running=()=>{ try{ return execFileSync('pgrep',['-f','^'+solver]).toString().trim()!=='' }catch{ return false } };
  await session(['--beispiele','1000','--solver',solver],async()=>{ await a.until(`document.querySelector('.steps')`,'Beispiele',20000); await a.run(`document.querySelector('.steps [data-v="4"]').click()`); await press('run'); await a.until(`U.busy`,'läuft'); let seen=false; for(const end=Date.now()+10000;linux&&!seen&&Date.now()<end;){ seen=running(); await a.sleep(5) }
    const t=Date.now(); await press('stop'); await a.until(`!U.busy`,'abgebrochen'); check('Laufendes HiGHS abgebrochen, nichts gespeichert',Date.now()-t<2000&&(!linux||seen&&!running())&&await a.run(`return !P().result&&document.querySelector('#toast').textContent.includes('Abgebrochen')`),`${linux?'Prozess gesehen: '+seen:'Prozess nicht nachweisbar'}, ${Date.now()-t} ms`) });
}catch(e){ check(e.message,false); await a?.shot(out+'/fehler.png').catch(()=>{}) }
fs.rmSync(root,{recursive:true,force:true}); console.log(bad?`${bad} Prüfung(en) fehlgeschlagen`:'Alle Prüfungen bestanden'); process.exit(bad?1:0);
