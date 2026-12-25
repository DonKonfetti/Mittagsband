// Ablauftest am echten Programm: node tests/ablauf.mjs <programm> <ausgabeordner>
// Schüler aufnehmen, Wunsch wählen, abbrechen, verteilen, Liste – nur mit der Tastatur.
import {open} from './webdriver.mjs';
import fs from 'node:fs'; import {execFileSync} from 'node:child_process';
const [binary,out]=process.argv.slice(2); fs.mkdirSync(out,{recursive:true});
let bad=0; const check=(label,ok,extra='')=>{ if(!ok)bad++; console.log((ok?'OK    ':'FEHLER')+' '+label+(extra===''?'':` (${extra})`)) };
const a=await open(binary,['--beispiele','60']);
const focus=()=>a.run(`const e=document.activeElement;const s=e.closest('.steps')&&e.querySelector('b').textContent;return s?'Schritt '+s:e.id||e.name||(e.getAttribute('aria-label')||e.textContent).trim()`);
/* Mit Tab bis zum Element gehen; beweist, dass es ohne Maus erreichbar ist. */
const tabTo=async(want,max=90)=>{ for(let i=0;i<max;i++){ if((await focus()).startsWith(want))return true; await a.keys('Tab') } throw Error('Mit Tab nicht erreichbar: '+want+', zuletzt '+await focus()) };
try{
  await a.until(`document.querySelector('#rows tr')`,'Startansicht'); await a.shot(out+'/1-schueler.png');
  await tabTo('+ Schüler aufnehmen'); await a.keys('Enter'); await a.until(`document.querySelector('#dlg').open`,'Dialog');
  await a.keys('Enter'); await a.until(`document.querySelectorAll('#dlg .err:not(:empty)').length===4`,'vier Pflichtfeldhinweise'); check('Pflichtfelder werden gemeldet, Fokus im ersten',await focus()==='first');
  await a.keys('Mia','Tab','Sommer','Tab','4','Tab','w'); const values=await a.run(`const f=document.querySelector('#dlg form');return [f.grade.value,f.gender.value].join()`); check('Auswahlfelder per Tastatur',values==='4,female',values);
  check('Stammgruppen werden vorgeschlagen',await a.run(`return [...document.querySelectorAll('#hl option')].map(o=>o.value).join()==='Adler,Eulen,Füchse,Koalas,Luchse,Waschbären'`)); await a.keys('Tab','Eulen');
  await a.shot(out+'/2-dialog.png'); await tabTo('Speichern'); if(await focus()!=='Speichern')await a.keys('Tab'); await a.keys('Enter');
  await a.until(`!document.querySelector('#dlg').open&&document.body.innerText.includes('Sommer, Mia')`,'Mia in der Liste'); check('Schüler aufgenommen',true);
  await tabTo('Schritt Kurse',20); await a.keys('Enter'); await a.until(`document.querySelector('.matrix')`,'Kurse'); await a.shot(out+'/3-kurse.png');
  await tabTo('Weiter zu Wünsche'); await a.keys('Enter'); await a.until(`document.querySelector('#wul')`,'Wünsche');
  /* Mit dem Mausrad über der Liste drehen: Der letzte Name muss erreichbar sein, Suche und Fußzeile bleiben stehen. */
  if(process.platform==='linux'){ const [x,y]=await a.run(`const r=document.querySelector('#wul').getBoundingClientRect();return [r.left+60,Math.min(r.top+80,innerHeight-80)].map(Math.round)`), id=execFileSync('xdotool',['search','--onlyvisible','--name','^Mittagsband$']).toString().trim().split('\n').pop();
    execFileSync('xdotool',['mousemove','--window',id,String(x),String(y),'click','--repeat','80','--delay','8','5']); await a.sleep(500) } else await a.run(`document.querySelector('#wul').scrollTop=1e6`);
  check('Schülerliste scrollt bis zum letzten Namen',await a.run(`const u=document.querySelector('#wul'),b=u.lastElementChild.getBoundingClientRect(),f=document.querySelector('.foot').getBoundingClientRect(),q=document.querySelector('#wq').getBoundingClientRect(),t=document.querySelector('.top').getBoundingClientRect();return u.scrollTop>0&&b.bottom<=f.top+1&&q.top>=t.bottom`)); await a.shot(out+'/3b-wunschliste.png');
  await tabTo('w1-0'); await a.shiftTab(); await a.run(`document.querySelector('#wq').focus()`); await a.keys('Sommer, Mia'); await a.until(`document.querySelectorAll('#wul li').length===1`,'Suche'); await a.keys('Tab','Tab','Enter'); await a.until(`document.querySelector('.wf h2').textContent==='Mia Sommer'`,'Mia gewählt');
  await tabTo('w1-0'); await a.keys('ArrowDown'); await a.until(`document.querySelector('.cb li[data-o]')`,'Kursliste'); await a.shot(out+'/4-wunsch.png');
  check('Gesperrter Kurs zeigt Grund',await a.run(`return [...document.querySelectorAll('.cb li[aria-disabled]')].some(l=>l.textContent.includes('Basketballnur Klasse 5–10'))`)); await a.keys('Escape');
  // Ohne Pause tippen: Eingaben dürfen beim Speichern nicht verloren gehen.
  await a.keys('Thea','Enter','Cho','Enter','Gar','Enter'); await a.until(`waiting===0`,'gespeichert');
  const wishes=await a.run(`return ['w1-0','w1-1','w3-0'].map(i=>document.getElementById(i).value).join()`); check('Schnelles Tippen',wishes==='Theater,Chor,Garten',wishes);
  check('Im Kern gespeichert',await a.run(`const k=U.ws,p=P();return p.wishes[k][1].length===2&&p.wishes[k][3].length===1`)); await a.shot(out+'/5-wuensche.png');
  await a.run(`document.activeElement.blur()`); await tabTo('Schritt Verteilen',20); await a.keys('Enter'); await a.until(`document.querySelector('[data-act=run]')`,'Verteilen'); await a.shot(out+'/6-verteilen.png');
  await tabTo('Jetzt verteilen'); await a.keys('Enter'); await a.until(`document.querySelector('[data-act=stop]')`,'läuft'); await a.shot(out+'/7-laeuft.png');
  let t=Date.now(); await a.keys('Enter'); await a.until(`!U.busy`,'abgebrochen'); t=Date.now()-t; check('Abbruch unter 2 s, nichts geändert',t<2000&&await a.run(`return P().result===null`),t+' ms');
  await a.run(`A.run();document.querySelector('[data-act=stop]').click()`); await a.until(`!U.busy`,'sofort abgebrochen'); await a.sleep(300); check('Abbruch vor dem Start der Berechnung',await a.run(`return P().result===null&&U.step===4`));
  await tabTo('Jetzt verteilen'); await a.keys('Enter'); await a.until(`U.step===5`,'Listen',15000); await a.shot(out+'/8-listen.png');
  await tabTo('Nach Schüler'); await a.keys('Enter'); const row=await a.run(`return [...document.querySelectorAll('.lt tr')].find(r=>r.textContent.includes('Sommer')).innerText.replace(/\\s+/g,' ')`); check('Mia hat drei Kurse',!row.includes('fehlt'),row); await a.shot(out+'/9-nach-schueler.png');
  // Listen je Stammgruppe: jeder Schüler genau einmal, ohne Stammgruppe am Ende, gedruckt je Gruppe ab einer neuen Seite
  await a.run(`window.__sg=(k,g)=>{const s=S.students[k],y=S.years[2026][k];return core('save_student',{student:{id:k,first:s.first,last:s.last,gender:s.gender,grade:y.grade,group:g,status:y.status,marks:y.marks,period:P().id,participates:true},confirmed:false})};window.__lone=P().part.find(k=>k!==U.ws);window.__gone=false;__sg(__lone,'').then(resync).then(()=>window.__gone=true)`); await a.until('__gone','Stammgruppe entfernt'); check('Verteilung bleibt nach geänderter Stammgruppe gültig',await a.run(`return P().result.stale===false`));
  await tabTo('Nach Stammgruppe'); await a.keys('Enter'); await a.shot(out+'/9b-nach-stammgruppe.png');
  const homesShown=await a.run(`return [...document.querySelectorAll('.home h2')].map(h=>h.firstChild.textContent.trim())`); check('Stammgruppen alphabetisch, ohne Eintrag zuletzt',homesShown.join()==='Stammgruppe Adler,Stammgruppe Eulen,Stammgruppe Füchse,Stammgruppe Koalas,Stammgruppe Luchse,Stammgruppe Waschbären,Ohne Stammgruppe',homesShown.join());
  check('Jeder Schüler steht genau einmal in den Listen',await a.run(`const names=[...document.querySelectorAll('.home tbody td:first-child')].map(t=>t.textContent).sort(), all=Object.keys(P().result.assign).map(sname).sort();return names.length>0&&names.join('|')===all.join('|')`));
  check('Mia steht bei den Eulen',await a.run(`return [...document.querySelectorAll('.home')].find(s=>s.textContent.includes('Sommer, Mia')).querySelector('h2').textContent.includes('Eulen')`));
  /* Mit 45 Schülern in einer Gruppe entsteht eine Folgeseite. Nur im Speicher, damit der Bestand gleich bleibt. */
  const sheets=await a.run(`const keep=JSON.stringify(S.years[2026]);P().part.filter(k=>k!==__lone).slice(0,45).forEach(k=>S.years[2026][k].group='Eulen');const d=new DOMParser().parseFromString(printPages(),'text/html');S.years[2026]=JSON.parse(keep);return [...d.querySelectorAll('section')].map(s=>[s.querySelector('h1').textContent,s.querySelector('p').textContent,s.querySelectorAll('tr').length-1])`);
  const owls=sheets.filter(s=>s[0].startsWith('Stammgruppe Eulen · ')); check('Druck: Folgeseite mit Namen und eigener Zählung',owls.length===2&&owls[0][1]==='Seite 1 von 2'&&owls[1][1]==='Seite 2 von 2'&&owls[0][2]===39,JSON.stringify(owls)); check('Druck: Ohne Stammgruppe zuletzt, alle Schüler dabei',sheets.at(-1)[0].startsWith('Ohne Stammgruppe · ')&&sheets.reduce((n,s)=>n+s[2],0)===await a.run(`return Object.keys(P().result.assign).length`));
  // Wunschverlust nur nach Rückfrage
  await a.run(`document.querySelector('.steps [data-v="1"]').click();document.querySelector('[data-part="'+U.ws+'"]').focus()`); await a.keys('Space'); await a.until(`document.querySelector('#ask').open`,'Rückfrage'); await a.shot(out+'/10-rueckfrage.png'); await a.keys('Escape');
  await a.until(`!document.querySelector('#ask').open`,'geschlossen'); check('Rückfrage abgelehnt: Teilnahme bleibt',await a.run(`return P().part.includes(U.ws)&&document.querySelector('[data-part="'+U.ws+'"]').checked`));
  await a.run(`window.__pair=P().part.filter(k=>hasW(P(),k)).slice(0,2);window.__done=false;for(const k of __pair)document.querySelector('[data-part="'+k+'"]').click();queue.then(()=>window.__done=true)`);
  for(const n of [1,2]){ await a.until(`document.querySelector('#ask').open`,n+'. Rückfrage'); await a.keys('Escape'); await a.sleep(200) } await a.until('__done','beide Rückfragen beantwortet'); check('Zwei schnelle Rückfragen nacheinander',await a.run(`return __pair.every(k=>P().part.includes(k))`));
  // Entfernter Schüler verschwindet mit dem letzten Laufnachweis
  await a.run(`window.__k=Object.keys(S.years[2026]).find(k=>!S.years[2025][k]&&S.periods.every(p=>p.year!==2026||p.part.includes(k)));core('remove_student',{student:__k,year:2026,confirmed:true}).then(resync)`); await a.until(`!S.years[2026][__k]&&S.students[__k]`,'Schüler entfernt');
  for(const id of ['p3','p2']){ await a.run(`U.pid='${id}';U.step=4;render();A.run()`); await a.until(`document.querySelector('#ask').open`,'Neu verteilen'); const t=await a.run(`return document.querySelector('#ask').innerText`); check(`Neu verteilen ${id}: Löschen ${id==='p2'?'angekündigt':'noch nicht nötig'}`,t.includes('1 bereits entfernter Schüler')===(id==='p2')); if(id==='p2')await a.shot(out+'/12-neu-verteilen.png'); await a.run(`document.querySelector('#ask [data-r="1"]').click()`); await a.until(`!U.busy&&U.step===5`,'neu verteilt',15000) }
  check('Entfernter Schüler ist ganz gelöscht',await a.run(`return !S.students[__k]`)); await a.run(`U.pid='p3';render()`);
  // Lizenzhinweise per Tastatur öffnen und aufklappen; danach kehrt der Fokus zurück
  await a.run(`document.activeElement.blur()`); await tabTo('Lizenzhinweise'); await a.keys('Enter'); await a.until(`document.querySelector('#dlg').open`,'Lizenzhinweise'); const listed=await a.run(`return document.querySelectorAll('.lic details').length`); check('Lizenzhinweise nennen alle Bausteine',listed>300,listed);
  await a.run(`[...document.querySelectorAll('.lic summary')].find(s=>s.textContent.startsWith('tauri ')).focus()`); await a.keys('Enter'); await a.until(`document.querySelector('.lic details[open] pre')`,'Lizenztext'); check('Lizenztext lesbar',await a.run(`return document.querySelector('.lic pre').textContent.includes('Permission is hereby granted')`)); await a.shot(out+'/13-lizenzen.png');
  await a.keys('Escape'); await a.until(`!document.querySelector('#dlg').open`,'Lizenzhinweise geschlossen'); check('Fokus zurück auf Lizenzhinweise',await focus()==='Lizenzhinweise');
  // Kleinstes Fenster
  await a.call('POST','/window/rect',{width:800,height:600}); await a.sleep(300); for(const i of [1,2,3,4,5]){ await a.run(`document.querySelector('.steps [data-v="${i}"]').click()`); const o=await a.run(`return document.documentElement.scrollWidth-innerWidth`); check('Kein Überlauf bei 800 px, Schritt '+i,o<=0,o) } await a.shot(out+'/11-schmal.png');
}catch(e){ check(e.message,false); await a.shot(out+'/fehler.png').catch(()=>{}) }
await a.close(); console.log(bad?`${bad} Prüfung(en) fehlgeschlagen`:'Alle Prüfungen bestanden'); process.exit(bad?1:0);
