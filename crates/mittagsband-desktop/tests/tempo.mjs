// Reaktionszeiten am echten Programm: node tests/tempo.mjs <programm> [schüler]
import {open} from './webdriver.mjs';
const [binary,students='500']=process.argv.slice(2), a=await open(binary,['--beispiele',students]);
await a.until(`document.querySelector('#rows tr')`,'Start',20000);
// Bis zum nächsten gezeichneten Bild messen, je zwölf Wiederholungen.
const measure=async(label,action,limit)=>{ await a.run(`window.__m=null;(async()=>{const l=[];for(let n=0;n<12;n++){const s=performance.now();await (async()=>{${action}})();await new Promise(r=>requestAnimationFrame(()=>setTimeout(r)));l.push(performance.now()-s);await new Promise(r=>setTimeout(r,30))}window.__m=l.sort((a,b)=>a-b)})().catch(e=>window.__m='Fehler '+e)`); await a.until('window.__m',label,30000); const m=await a.run('return window.__m'); if(!Array.isArray(m))throw Error(m); const ok=m[11]<limit; console.log((ok?'OK    ':'ZU LANGSAM')+` ${label}: Median ${m[6].toFixed(0)} ms, Maximum ${m[11].toFixed(0)} ms`) };
await measure('Schülerliste aufbauen',`A.step({dataset:{v:1}})`,100);
await measure('Name suchen',`const q=document.querySelector('#q');q.value=n%2?'mül':'an';q.dispatchEvent(new Event('input',{bubbles:true}))`,100);
await measure('Nächster Schüler (Anzeige)',`if(U.step!==3)A.step({dataset:{v:3}});A.wnext()`,100);
await measure('Zulässige Kurse vom Kern',`OPT={key:'',days:null};await options()`,100);
await measure('Wunsch wählen (Anzeige)',`const p=P(),o=p.offers.filter(o=>o.day===3&&!o.grades.length);setWishes(3,[o[n%2].id])`,100);
await a.until('waiting===0','Speichern',60000);
await measure('Wunsch im Kern speichern',`const p=P(),o=p.offers.filter(o=>o.day===3&&!o.grades.length);setWishes(3,[o[n%2].id]);await queue`,1000);
await measure('Teilnahme speichern (Anzeige samt Kern)',`const k=P().part[0],o=!P().wishes[k]||n;const r=await core('set_participation',{period:U.pid,student:Object.keys(S.years[P().year])[5],included:n%2===1,confirmed:true});S=r.saved;render()`,1000);
await measure('Kursmatrix aufbauen',`A.step({dataset:{v:2}})`,100);
await measure('Schülerübernahme öffnen',`const x={id:null,name:'Neu',start:'2027-09-01',end:'2028-01-31',days:[1],wishes:2,source:null,students:[]};takeDlg(x,await core('plan_period',{period:x}))`,500);
// Teilnahme und Wünsche haben sich geändert, die Listen brauchen eine neue Verteilung.
await a.run(`document.querySelector('#dlg').close();A.run()`);
await a.until(`U.busy||document.querySelector('#ask[open]')`,'Verteilen beginnt');
await a.run(`document.querySelector('#ask[open] [data-r="1"]')?.click()`);
await a.until(`!U.busy&&U.step===5&&document.querySelector('.lists div')`,'Verteilen',120000);
await measure('Listen: Kurstag wechseln',`const d=P().days;A.ld({dataset:{v:d[n%d.length]}})`,200);
await measure('Listen: Nach Kurs',`A.lt({dataset:{v:'s'}});A.lt({dataset:{v:'k'}})`,400);
await a.close();
