// Eingebautes HiGHS im echten Fenster: node tests/highs.mjs <programm> <mittagsband-cli> <ausgabeordner> [schülerzahl]
// Verteilt erfundene Schüler in einem temporären Ordner, misst die Dauer und bricht eine Verteilung mit 1000 Schülern ab.
import {open} from './webdriver.mjs';
import {execFileSync} from 'node:child_process';
import fs from 'node:fs'; import os from 'node:os'; import path from 'node:path';
const [binary,cli,out,count='200']=process.argv.slice(2); fs.mkdirSync(out,{recursive:true});
let bad=0; const check=(label,ok,extra='')=>{ if(!ok)bad++; console.log((ok?'OK    ':'FEHLER')+' '+label+(extra===''?'':` (${extra})`)) };
const root=fs.mkdtempSync(path.join(os.tmpdir(),'mittagsband-highs-')), press=act=>a.run(`document.querySelector('[data-act="${act}"]').click()`), command=(dir,...args)=>execFileSync(cli,['--data-dir',dir,...args],{stdio:'ignore'});
let a; const session=async(args,action)=>{ a=await open(binary,args); try{ await a.until(`document.querySelector('.steps')`,'Start',20000); await action() }finally{ await a.close(); a=null } };
/* Beispieldaten selbst nutzen die Testberechnung. Als eigene Planung übernommen, rechnet HiGHS. */
const planning=async n=>{ const dir=path.join(root,'planung-'+n), file=path.join(root,n+'.json'); await session(['--beispiele',n],async()=>command(path.dirname(await a.run('return START.file')),'export','--output',file)); command(dir,'init'); command(dir,'restore','--input',file,'--yes'); return dir };
/* Die Periode ohne Verteilung wählen. */
const ready=async()=>{ await a.run(`const p=S.periods.find(p=>!p.result); Object.assign(U,{pid:p.id,step:4}); render()`); return a.run(`return !P().result&&!document.querySelector('[data-act=run]').disabled`) };
try{
  await session(['--data-dir',await planning(count)],async()=>{ check('HiGHS ohne Installation bereit',await ready()); await a.shot(out+'/h1-bereit.png');
    const t=Date.now(); await press('run'); await a.until(`!U.busy&&U.step===5`,'verteilt',90000); const r=await a.run(`const r=P().result;return {optimal:r.optimal,zeitlimit:r.timed_out,ohneErfuelltenWunsch:Object.keys(P().wishes).filter(k=>hasW(P(),k)&&!Object.values(r.assign[k]).some(x=>x[1])).length}`); check(count+' Schüler verteilt',r.optimal||r.zeitlimit,`${((Date.now()-t)/1000).toFixed(1)} s, ${JSON.stringify(r)}`); await a.shot(out+'/h2-listen.png') });
  await session(['--data-dir',await planning('1000')],async()=>{ await ready(); const r=await a.run(`return (async()=>{ document.querySelector('[data-act=run]').click(); await new Promise(r=>setTimeout(r,150)); const t=performance.now(); await core('wish_options',{period:P().id,student:P().part[0]}); const answer=Math.round(performance.now()-t), busy=U.busy==='run'; document.querySelector('[data-act=stop]')?.click(); return {answer,busy} })()`); check('Fenster antwortet während der Berechnung',r.busy&&r.answer<100,r.answer+' ms');
    const t=Date.now(); await a.until(`!U.busy`,'abgebrochen',30000); check('Laufende Berechnung abgebrochen, nichts gespeichert',await a.run(`return !P().result&&document.querySelector('#toast').textContent.includes('Abgebrochen')`),Date.now()-t+' ms') });
}catch(e){ check(e.message,false); await a?.shot(out+'/fehler.png').catch(()=>{}) }
fs.rmSync(root,{recursive:true,force:true}); console.log(bad?`${bad} Prüfung(en) fehlgeschlagen`:'Alle Prüfungen bestanden'); process.exit(bad?1:0);
