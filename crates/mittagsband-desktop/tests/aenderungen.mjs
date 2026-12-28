// Änderungen durch andere Programme bei offener Oberfläche: node tests/aenderungen.mjs <programm> <mittagsband-cli> <ausgabeordner>
// Arbeitet nur in einem temporären Ordner. Die CLI steht auch für einen KI-Agenten: Beide speichern über denselben Kern.
import {open} from './webdriver.mjs';
import {execFileSync,spawn} from 'node:child_process';
import fs from 'node:fs'; import os from 'node:os'; import path from 'node:path';
const [binary,cli,out]=process.argv.slice(2); fs.mkdirSync(out,{recursive:true});
let bad=0; const check=(label,ok,extra='')=>{ if(!ok)bad++; console.log((ok?'OK    ':'FEHLER')+' '+label+(extra===''?'':` (${extra})`)) };
const root=fs.mkdtempSync(path.join(os.tmpdir(),'mittagsband-aenderungen-')), dir=path.join(root,'planung'), file=path.join(dir,'mittagsband.sqlite'), input=path.join(root,'daten.json');
const mb=(...args)=>execFileSync(cli,['--data-dir',dir,...args],{stdio:'ignore'}), bring=data=>{ fs.writeFileSync(input,JSON.stringify({schema_version:1,...data})); mb('import','--input',input,'--strict','--yes') };
/* Wie ein Agent: ein weiterer Kurs mit Angebot am einzigen Kurstag. */
const course=(id,name)=>bring({courses:[{id,name,leader:''}],offers:[{id:'o-'+id,day_id:'d1',course_id:id}],restrictions:[{offer_id:'o-'+id,condition:{max_participants:{value:20}}}]});
const pupil=(id,first,last)=>bring({students:[{id,first_name:first,last_name:last,gender:'female'}],student_years:[{start_year:2026,student_id:id,grade:4,status:'active'}],participations:[{period_id:'p1',student_id:id}]});
let a; const text=()=>a.run(`return document.querySelector('#main').innerText`), step=n=>a.run(`document.querySelector('.steps [data-v="${n}"]').click()`), shows=(what,label=what)=>a.until(`document.querySelector('#main').innerText.includes(${JSON.stringify(what)})`,label);
const settled=()=>a.until(`!looking&&!jobs`,'Prüfung beendet'), back=async()=>{ await a.run(`return refresh().then(()=>true)`); await settled() }, dialogs=()=>a.run(`return document.querySelectorAll('dialog[open]').length`);
const session=async(name,action)=>{ a=await open(binary,['--data-dir',dir]); try{ await a.until(`!booting&&document.querySelector('#main button')`,'Start'); await action(); await a.shot(`${out}/${name}.png`) }finally{ await a.close(); a=null } };
try{
  await session('aenderungen-1-willkommen',async()=>{ await back(); check('Ohne Planung bleibt die Startseite',(await text()).includes('Willkommen')&&!fs.existsSync(dir));
    mb('init'); await back(); await shows('Noch keine Periode'); check('Anderswo angelegte Planung erscheint ohne Neustart',true);
    mb('import','--input',path.join(import.meta.dirname,'../../../examples/planning.json'),'--strict'); await back(); await shows('Beispiel, Mira'); check('Erste Periode erscheint ohne Neustart',true) });

  await session('aenderungen-2-schritte',async()=>{
    /* Der gemeldete Fall: Kurse anlegen lassen, dann auf „Kurse“ wechseln. */
    for(const [id,name] of [['k1','Garten'],['k2','Chor'],['k3','Schach']])course(id,name);
    check('Vor dem Wechsel gilt der alte Stand',await a.run(`return Object.keys(S.courses).length===1`)); await step(2); await shows('Schach'); const seen=await text(); check('Drei neue Kurse erscheinen beim Wechsel auf „Kurse“',['Garten','Chor','Schach'].every(n=>seen.includes(n))); check('Ein Hinweis nennt die Änderung',await a.run(`return document.querySelector('#toast').textContent.includes('an anderer Stelle geändert')`)); await a.shot(out+'/aenderungen-2-kurse.png');

    /* Unverändert: nichts neu zeichnen, auch wenn dieselbe Datei neu geschrieben wurde. */
    await a.run(`window.__n=0; const old=render; window.render=()=>{ __n++; old() }`); const now=new Date(); fs.utimesSync(file,now,now); await back(); await back(); check('Ohne Änderung wird nichts neu gezeichnet',await a.run(`return __n===0`)); await step(1); await settled(); check('Schrittwechsel ohne Änderung zeichnet einmal',await a.run(`return __n===1`),await a.run(`return __n`));

    /* Suche, Filter, Fokus und Textcursor bleiben. */
    pupil('s2','Ada','Beispiel'); await back(); await shows('Beispiel, Ada'); await a.run(`document.querySelector('#fg').value='4'; document.querySelector('#fg').dispatchEvent(new Event('change',{bubbles:true})); document.querySelector('#q').focus()`); await a.keys('beisp'); await a.run(`document.querySelector('#q').setSelectionRange(2,3)`); pupil('s3','Ben','Beispiel'); await back(); await shows('Beispiel, Ben');
    check('Suche, Filter, Fokus und Textcursor bleiben erhalten',await a.run(`const q=document.querySelector('#q'); return document.activeElement===q&&q.value==='beisp'&&q.selectionStart===2&&q.selectionEnd===3&&document.querySelector('#fg').value==='4'&&!document.querySelector('#rows').innerText.includes('Mira')`)); await a.keys('x'); check('Weitertippen geht ohne neuen Klick',await a.run(`return U.q==='bexsp'`));
    await a.run(`U.q='';U.fg='';render();document.querySelector('[data-part="s2"]').focus()`); pupil('s4','Cem','Beispiel'); await back(); await shows('Beispiel, Cem'); check('Der Fokus bleibt auf dem Häkchen des Schülers',await a.run(`return document.activeElement.dataset.part==='s2'`)) });

  await session('aenderungen-3-formular',async()=>{ await step(2); await settled(); await a.click('+ Neuer Kurs'); await a.keys('Theater'); course('k4','Zirkus'); await back(); check('Offenes Formular bleibt samt Eingabe',await a.run(`return document.querySelector('#dlg').open&&document.querySelector('#dlg [name=name]').value==='Theater'&&!S.courses.k4&&due`)); await a.keys('Escape'); await shows('Zirkus','Nachholen nach dem Formular'); check('Nach dem Schließen erscheint die Änderung',true);
    /* Das Formular öffnet sich, während die Prüfung läuft: Es beruht auf dem alten Stand und darf ihn nicht zurückholen. */
    course('k5','Judo'); await a.run(`refresh(); courseDlg('c1')`); await settled(); check('Während der Prüfung geöffnetes Formular bleibt offen',await a.run(`return document.querySelector('#dlg').open&&!S.courses.k5`)); await a.run(`document.querySelector('#dlg [name=lead]').value='Neu'; document.querySelector('#dlg button.main').click()`); await a.until(`document.querySelector('#ask').open`,'Konflikt'); check('Sein Speichern bleibt ein Konflikt',await a.run(`return document.querySelector('#ask').innerText.includes('Nicht gespeichert')&&!!S.courses.k5&&S.courses.c1.lead!=='Neu'`)); await a.keys('Escape'); await a.until(`!document.querySelector('dialog[open]')`,'geschlossen');
    /* Rückfrage und gedrückte Maustaste. */
    course('k6','Töpfern'); await a.run(`box('Frage','Text','Ja')`); await a.until(`document.querySelector('#ask').open`,'Rückfrage'); await back(); check('Offene Rückfrage: noch nicht neu geladen',await a.run(`return !S.courses.k6`)); await a.keys('Escape'); await shows('Töpfern'); course('k7','Yoga'); await a.run(`document.querySelector('.steps [data-v="1"]').dispatchEvent(new PointerEvent('pointerdown',{bubbles:true,button:0}))`); await back(); check('Gedrückter Schalter bleibt bis zum Loslassen',await a.run(`return !S.courses.k7`)); await a.run(`document.querySelector('.steps [data-v="1"]').dispatchEvent(new PointerEvent('pointerup',{bubbles:true,button:0}))`); await shows('Yoga') });

  await session('aenderungen-4-wuensche',async()=>{ await a.run(`U.step=3;U.ws='s2';render();document.querySelector('.wf input').focus()`); await a.keys('Gar'); course('k8','Mathe'); await back(); check('Angefangene Wunscheingabe bleibt stehen',await a.run(`return document.activeElement.value==='Gar'&&!!CB&&!S.courses.k8`)); await a.keys('Escape'); await a.until(`S.courses.k8`,'Nachholen nach der Eingabe'); check('Danach geladen, Fokus bleibt in der Eingabe',await a.run(`return document.activeElement===document.querySelector('.wf input')&&U.ws==='s2'`));
    /* Eingereihte Wünsche: alle speichern, dann nachsehen. */
    await a.run(`for(let i=0;i<9;i++)setWishes(2,i%2?[]:['o-k1']); refresh()`); check('Während des Speicherns wird gewartet',await a.run(`return jobs>0&&due`)); await a.until(`!jobs&&!due&&!looking`,'gespeichert'); check('Eingereihte Wünsche sind gespeichert',await a.run(`return core('reload').then(s=>s.periods[0].wishes.s2[2].join()==='o-k1')`)&&await dialogs()===0);
    /* Wunsch direkt nach der Übernahme: beruht schon auf dem neuen Stand. */
    pupil('s5','Dana','Beispiel'); await a.run(`return refresh().then(()=>{ setWishes(2,['o-k2']) })`); await settled(); check('Speichern unmittelbar nach dem Laden gelingt',await a.run(`return S.periods[0].wishes.s2[2].join()==='o-k2'&&!!S.students.s5`)&&await dialogs()===0);
    /* Der gewählte Schüler nimmt nicht mehr teil: Der Fokus darf nicht in fremde Wünsche geraten. */
    await a.run(`document.querySelector('.wf input').focus()`); mb('participant','remove','--period','p1','--student','s2','--yes'); await back(); check('Entfernter Schüler: Fokus nicht in den Wünschen eines anderen',await a.run(`return U.ws!=='s2'&&!document.activeElement.closest('.wf')&&document.activeElement.matches('[aria-current=step]')`)) });

  await session('aenderungen-5-vorgaenge',async()=>{ await a.run(`U.busy='run';render()`); course('k9','Imkern'); await back(); check('Während einer Verteilung wird nicht neu geladen',await a.run(`return !S.courses.k9&&due`)); await a.run(`U.busy=false;render();caughtUp()`); await a.until(`S.courses.k9`,'Nachholen nach der Verteilung');
    await a.run(`window.__free=null; block('Warten',()=>new Promise(r=>__free=r))`); course('k10','Robotik'); await back(); check('Während einer Sicherung wird nicht neu geladen',await a.run(`return !S.courses.k10&&due`)); await a.run(`__free()`); await a.until(`S.courses.k10`,'Nachholen nach der Sicherung');
    /* Echte Verteilung, während die CLI etwas ändert: Ergebnis oder Konflikt, danach der gespeicherte Stand. */
    await step(4); await settled(); await a.run(`document.querySelector('[data-act=run]').click()`); await a.until(`!U.busy&&P().result`,'verteilt',70000); course('k11','Kochen'); await back(); await a.until(`S.courses.k11`,'nach der Verteilung'); check('Fertige Listen zeigen den gespeicherten Stand',await a.run(`return core('reload').then(s=>JSON.stringify(s)===JSON.stringify(S))`)&&await a.run(`return U.step===5`));
    /* Vorübergehend nicht lesbar: weder Fehlermeldung noch leere Ansicht. */
    const before=await text(); fs.renameSync(file,file+'-weg'); await back(); check('Fehlende Datei: Ansicht bleibt, keine Meldung',await text()===before&&await dialogs()===0); fs.renameSync(file+'-weg',file); course('k12','Tanzen'); await back(); await a.until(`S.courses.k12`,'wieder lesbar'); check('Danach geht es ohne Neustart weiter',true);
    /* Die offene Periode ist weg. */
    mb('period','delete','--period','p1','--yes'); await back(); await shows('Noch keine Periode'); check('Gelöschte Periode verschwindet ohne Fehler',await dialogs()===0) });

  /* Echter Fensterwechsel: Ein zweites Fenster nimmt den Fokus und gibt ihn beim Schließen zurück. */
  await session('aenderungen-6-fokus',async()=>{ await a.run(`window.__f=0; const old=refresh; window.refresh=()=>{ __f++; return old() }`); const other=spawn(binary,['--data-dir',path.join(root,'zweites')],{stdio:'ignore'}); try{ await a.until(`!document.hasFocus()`,'zweites Fenster vorn',20000); bring({periods:[{id:'p2',start_year:2026,name:'Winter',start:'2027-01-01',end:'2027-05-31',max_wishes:1,scores:['1']}],days:[{id:'d2',period_id:'p2',weekday:3}]}); check('Im Hintergrund wird nicht abgefragt',await a.sleep(1500).then(()=>a.run(`return __f===0&&!S.periods.length`))) }finally{ const ended=new Promise(r=>other.once('exit',r)); other.kill(); await ended } await shows('Winter','Neuer Stand nach dem Zurückwechseln'); check('Zurückwechseln ins Fenster zeigt die Änderung',true) });
}catch(e){ check(e.message,false); await a?.shot(out+'/fehler.png').catch(()=>{}) }
fs.rmSync(root,{recursive:true,force:true}); console.log(bad?`${bad} Prüfung(en) fehlgeschlagen`:'Alle Prüfungen bestanden'); process.exit(bad?1:0);
