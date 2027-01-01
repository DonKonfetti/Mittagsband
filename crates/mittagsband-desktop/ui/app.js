'use strict';
/* Sie zeigt den Stand des Kerns und schickt Änderungen dorthin;
   ob etwas zulässig ist, entscheidet immer der Kern. */
const $=(s,r=document)=>r.querySelector(s), $$=(s,r=document)=>[...r.querySelectorAll(s)];
const esc=s=>String(s).replace(/[&<>"'\r]/g,c=>({'\r':'&#13;','&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const DAY=['','Montag','Dienstag','Mittwoch','Donnerstag','Freitag','Samstag','Sonntag'];
const STEP=['','Schüler','Kurse','Wünsche','Verteilen','Listen'];
const GEN={female:'weiblich',male:'männlich',diverse:'divers'}, STAT={active:'aktiv',inactive:'inaktiv',departed:'ausgeschieden'};
const GRADES=Object.fromEntries(Array.from({length:10},(_,i)=>[i+1,i+1]));
const collator=new Intl.Collator('de'), cmp=collator.compare;
const yl=y=>`${y}/${String((y+1)%100).padStart(2,'0')}`, de=d=>d.split('-').reverse().join('.');
/* Als Grafik, weil nicht jede Systemschrift ein Häkchen enthält. */
const BIN='<svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.5 4.5h11M6 4.5v-2h4v2M4 4.5l.6 9h6.8l.6-9M6.6 7v4M9.4 7v4"/></svg>';
const LOGO='<svg viewBox="0 0 96 96" width="26" height="26" aria-hidden="true"><rect width="96" height="96" rx="24" fill="#294cb4"/><rect x="18" y="20" width="16" height="14" rx="4" fill="#a9bdf6"/><rect x="40" y="20" width="16" height="14" rx="4" fill="#a9bdf6"/><rect x="62" y="20" width="16" height="14" rx="4" fill="#a9bdf6"/><rect x="18" y="62" width="16" height="14" rx="4" fill="#a9bdf6"/><rect x="40" y="62" width="16" height="14" rx="4" fill="#a9bdf6"/><rect x="62" y="62" width="16" height="14" rx="4" fill="#a9bdf6"/><rect x="18" y="40" width="60" height="16" rx="5" fill="#ffc94d"/></svg>'; // wie icons/icon.svg
const EXTERN='<svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M9.5 2.5h4v4M13.5 2.5 7.5 8.5M11.5 9.5v4h-9v-9h4"/></svg>';
const TICK='<svg viewBox="0 0 16 16" width="14" height="14" fill="none" stroke="currentColor" stroke-width="2.4" aria-hidden="true"><path d="M3 8.5l3.3 3.3L13 5"/></svg>';
const CHEVRON='<svg viewBox="0 0 12 12" width="12" height="12" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M4.2 2l4 4-4 4"/></svg>';
const CALENDAR='<svg viewBox="0 0 16 16" width="16" height="16" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="M2.5 3.5h11v10h-11zM2.5 6.8h11M5.3 1.8v3M10.7 1.8v3"/></svg>';
const SUN='<svg viewBox="0 0 16 16" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" aria-hidden="true"><circle cx="8" cy="8" r="2.8"/><path d="M8 1.2v1.6M8 13.2v1.6M1.2 8h1.6M13.2 8h1.6M3.2 3.2l1.1 1.1M11.7 11.7l1.1 1.1M3.2 12.8l1.1-1.1M11.7 4.3l1.1-1.1"/></svg>';
const MOON='<svg viewBox="0 0 16 16" width="18" height="18" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linejoin="round" aria-hidden="true"><path d="M13.6 9.9A6 6 0 0 1 6.1 2.4a6 6 0 1 0 7.5 7.5z"/></svg>';
const pl=(n,a,b)=>`${n} ${n===1?a:b}`;

let S=null;
const U={pid:'',step:1,q:'',fg:'',fh:'',wq:'',wg:'',wh:'',open:false,ws:'',lt:'k',ld:1,busy:false,fail:null};
let START={}; // Antwort von `load`: Speicherort, Lesefehler, Rechenprogramm

/* ---------- Kern ---------- */
/* `adopting`: Zeigt die Oberfläche schon einen neuen Stand, wartet jeder Aufruf, bis auch der Kern ihn verwendet.
   Lehnt der Kern ihn ab, scheitern die wartenden als Konflikt: Ihre Eingaben beruhen auf einem Stand, den er nie hatte. */
let adopting;
const core=async(command,args)=>{ await adopting; return invoke(command,args) };
/* Fehler sind danach immer Objekte; Tauri lehnt manche Aufrufe nur mit einem Text ab. */
const invoke=(command,args)=>window.__TAURI__.core.invoke(command,args).catch(e=>{ throw e instanceof Object?e:Object.assign(new Error(e==null?'Unbekannter Fehler':String(e)),{name:'string'}) });
/* Unerwartete Fehler ins Betriebsprotokoll: nur Art und Stelle, denn ihr Text kann Namen enthalten.
   Fehler mit `code` hat der Kern gemeldet und schon selbst festgehalten. */
const reported=new WeakSet(); // Derselbe Fehler kann mehrere Fehlerbehandlungen durchlaufen.
function trouble(e){ try{ if(reported.has(e)||e?.code&&!(e instanceof Error))return; if(e instanceof Object)reported.add(e);
  const positions=[...String(e?.stack||'').matchAll(/app\.js:(\d{1,7}):(\d{1,7})/g)].slice(0,8).map(m=>[+m[1],+m[2]]);
  core('report_error',{kind:e instanceof Error?e.name:typeof e,positions}).catch(()=>{}) }catch{} }
addEventListener('error',e=>trouble(e.error??{stack:`app.js:${e.lineno}:${e.colno}`}));
addEventListener('unhandledrejection',e=>trouble(e.reason));
async function failed(e){ trouble(e); undone++;
  if(e?.code==='unclear'){ $('#dlg').close(); await resync(); return box('Bitte prüfen',e.message,'') }
  if(e?.code!=='conflict')return box('Das hat nicht geklappt',e?.message||String(e),'');
  await resync(); if(S)await box('Nicht gespeichert','Die Daten wurden an anderer Stelle geändert und neu geladen. Bitte prüfen Sie den neuen Stand und geben Sie Ihre Änderung noch einmal ein.',''); else if(e.message)await box('Das hat nicht geklappt',e.message,'') }
/* Gespeicherten Stand zeigen. Ist er nicht mehr lesbar, nichts Ungespeichertes stehen lassen.
   Ein offenes Formular beruht auf dem alten Stand und würde ihn beim Speichern zurückholen, daher schließen. */
const resync=()=>load(async()=>{ try{ S=await core('reload'); epoch++; $('#dlg').close(); OPT={key:'',days:null}; render() }catch(e){ trouble(e); await openPlan() } });
const boot=()=>load(openPlan);
/* Nacheinander, sonst könnte eine überholte Antwort die Ansicht hinter den Stand des Kerns zurücksetzen. */
let loads=Promise.resolve();
function load(job){ loading++; const r=loads.then(job).finally(()=>{ loading--; caughtUp() }); loads=r.catch(()=>{}); return r }
async function openPlan(){ const before=S; try{ START=await core('load') }catch(e){ trouble(e); START={...START,view:null,error:{message:e?.message||String(e)}} }
  S=START.view; epoch++; OPT={key:'',days:null}; if(before||!S)$('#dlg').close(); // Vor der ersten Planung beruht noch kein Formular auf einem Stand.
  $('#trial').hidden=!START.examples; $('#solver').textContent=START.examples?'Testberechnung ohne HiGHS: gute, aber nicht garantiert beste Verteilung.':''; render() }
/* Änderungen laufen nacheinander. `epoch` steigt, sobald der Stand neu geladen wurde: Was noch
   auf dem alten Stand beruht, darf dann nicht mehr gespeichert werden. Solange das Neuladen läuft, kennt ihn womöglich schon der Kern,
   aber noch nicht die Oberfläche. */
let queue=Promise.resolve(), waiting=0, epoch=0, loading=0;
let undone=0, sent; // gescheiterte oder noch offene Änderungen; zuletzt abgeschicktes Formular
const outdated=mine=>mine!==epoch||loading>0;
let jobs=0, begun=0; // Aufträge, die noch nicht fertig sind; alle bisherigen
const serial=job=>{ jobs++; begun++; const r=queue.then(job), end=()=>{ jobs--; caughtUp() }; queue=r.then(end,end); return r };
/* ---------- Änderungen durch andere Programme ---------- */
/* Geprüft wird beim Zurückwechseln ins Fenster (das Programm ruft dann `refresh` auf) und beim Wechsel
   von Schritt oder Periode. Neu geladen wird nie dazwischen: Formulare, angefangene Eingaben und alles,
   was noch gespeichert wird, beruhen auf dem gezeigten Stand. `caughtUp` holt es danach nach. */
const pressed=new Map(); let leaving=false, looking=false, due=false;
const quiet=()=>!loading&&!leaving&&!pressed.size&&!jobs&&!U.busy&&!blocked&&!CB?.inp.isConnected&&!$('dialog[open]');
const caughtUp=()=>{ if(due)refresh() };
async function refresh(){ due=true; if(looking||!quiet())return; looking=true; due=false; const at=epoch+begun;
  try{ const change=await core('check_stored'); if(change){ if(at===epoch+begun&&quiet())showStored(change); else due=true } }
  /* Gerade gesperrt oder nicht lesbar: Der gezeigte Stand bleibt, die nächste Gelegenheit prüft wieder, eine inzwischen eingetretene sofort. */
  catch(e){ trouble(e); if(!due){ due=true; return } }finally{ looking=false }
  caughtUp() }
/* Anzeigen und Übernehmen ohne Pause seit `quiet`, damit kein Formular mit dem alten Stand dazwischenkommt. */
function showStored({id,file,view}){ const focus=keepFocus(), before=U.step===3&&U.ws; S=view; epoch++; OPT={key:'',days:null}; U.fail=null; Object.assign(START,{file,error:null,damaged:false});
  adopting=invoke('adopt_stored',{id}).then(()=>{},()=>{ adopting=undefined; resync(); throw {code:'conflict'} }); adopting.catch(()=>{}); render(); focus(); if(U.step===3)sayStudent(before); toast('Die Planung wurde an anderer Stelle geändert und neu geladen.') }
/* Der Fokus kehrt auf dasselbe Bedienelement zurück, aber nie in die Wünsche eines anderen Schülers. */
function keepFocus(){ const a=document.activeElement, area=a?.closest('#nav,#main'); if(!area)return ()=>{};
  const inWishes=!!a.closest('.wf'), who=()=>inWishes&&U.pid+' '+U.ws, before=who(), key=e=>JSON.stringify([e.id,{...e.dataset}]), mine=key(a), all=()=>$$(a.tagName,area).filter(e=>key(e)===mine&&!e.disabled), n=all().indexOf(a), marked=a.type==='search'&&[a.selectionStart,a.selectionEnd];
  return ()=>{ const l=before===who()?all():[], b=l[n]||l[0]||inWishes&&before===who()&&$$(`.wf [data-cb="${a.dataset.cb||a.dataset.d}"]:not(:disabled)`).at(-1)||$('[aria-current=step]'); b?.focus({preventScroll:true}); if(marked&&b?.type==='search')b.setSelectionRange(...marked) } }
/* Verteilen fertig oder abgebrochen: Die Seitenleiste ließ sich währenddessen bedienen. Ein dort gedrückter Schalter wirkt noch, und der Fokus bleibt dort.
   Nach 5 Sekunden geht es trotzdem weiter, falls das Loslassen nie ankommt. */
async function finishRun(change){ for(let i=0;pressed.size&&i<250;i++)await new Promise(r=>setTimeout(r,20)); const focus=$('#nav').contains(document.activeElement)&&keepFocus(); change(); render(); if(focus)focus(); return !!focus }
const redraw=()=>{ const focus=keepFocus(); render(); focus() };
/* Den Fokusrahmen braucht nur, wer die Tastatur benutzt, siehe `.mouse` in style.css. */
addEventListener('pointerdown',()=>document.documentElement.classList.add('mouse'),true);
addEventListener('keydown',e=>{ if(!['Shift','Control','Alt','AltGraph','Meta'].includes(e.key))document.documentElement.classList.remove('mouse') },true);
/* Zwischen Drücken und Loslassen darf der Schalter nicht verschwinden, sonst geht der Klick verloren. Auch die Leertaste löst erst beim Loslassen aus. */
addEventListener('pointerdown',e=>{ if(e.button===0)pressed.set(e.pointerId,{}) },true);
addEventListener('keydown',e=>{ if(e.key===' '&&e.target.matches?.('button,[type=checkbox]'))pressed.set('space',{}) },true);
addEventListener('blur',e=>{ if(e.target===window)pressed.clear() }); // Losgelassen wird dann womöglich außerhalb.
/* Erst nach dem Klick, den das Loslassen auslöst, und nur, wenn nicht schon wieder gedrückt wurde. */
const released=what=>{ const press=pressed.get(what); setTimeout(()=>{ if(pressed.get(what)===press)pressed.delete(what); caughtUp() }) };
for(const name of ['pointerup','pointercancel'])addEventListener(name,e=>released(e.pointerId),true);
addEventListener('keyup',e=>{ if(e.key===' ')released('space') },true);
/* Speichert sofort. Ginge dabei etwas verloren, nennt eine Rückfrage vorher die Folgen;
   Löschbefehle fragen immer. `question` ergänzt Titel, Erklärung und Knopftext. */
const losses=l=>{ const parts=[l.wishes&&pl(l.wishes,'Wunsch','Wünsche'),l.offers&&pl(l.offers,'Kursangebot','Kursangebote'),l.allocations&&pl(l.allocations,'Zuteilung aus fertigen Listen','Zuteilungen aus fertigen Listen'),l.means&&'Ausgleichswerte für spätere Verteilungen'].filter(Boolean);
  return [parts.length&&`Dabei ${parts.length===1&&/^1 /.test(parts[0])?'geht':'gehen'} verloren: ${parts.join(', ')}.`,l.stale.length&&`Danach veraltet: die Verteilung von ${quoted(l.stale.map(id=>S.periods.find(p=>p.id===id)))}.`].filter(Boolean).join(' ') };
const quoted=periods=>periods.map(p=>`„${p.name} ${yl(p.year)}“`).join(', ');
const save=(command,args,message,question={},mine=epoch,form=$('#dlg form'))=>serial(async()=>{ try{
  if(outdated(mine))throw {code:'conflict'};
  let r=await core(command,{...args,confirmed:false});
  if(r.confirm){ if(!await box(question.title||'Änderung speichern?',[losses(r.confirm),question.text?.(r.confirm)].filter(Boolean).join(' ')||'Das lässt sich nicht rückgängig machen.',question.yes||'Speichern und entfernen'))return false;
    /* Die Zustimmung gilt nur für die gezeigten Folgen. */
    if(outdated(mine))throw {code:'conflict'};
    r=await core(command,{...args,confirmed:true}) }
  if(!waiting)S=r.saved; OPT={key:'',days:null}; toast(message); render(); return true }catch(e){ if(!fieldError(e,form))await failed(e); return false } });
/* Nennt der Kern ein Feld des abgeschickten, noch offenen Formulars, steht die Meldung dort. */
function fieldError(e,form){ const name=e?.field, at=name&&shown(form)&&$(`#dlg [data-e="${name}"]`); if(!at)return false;
  err(name,e.message.replace(/(\d{4})-(\d\d)-(\d\d)/g,'$3.$2.$1')); return true }

/* ---------- Dialoge ---------- */
/* Ein offener Dialog sperrt alles dahinter auch für Screenreader und hat deshalb eine eigene Meldung. */
let tt, said=''; const say=()=>$$('.toast').forEach(t=>t.textContent=said);
function toast(m){ said=m; say(); clearTimeout(tt); tt=setTimeout(()=>{ said=''; say() },3000) }
/* Rückfragen nacheinander zeigen, damit keine die andere verdrängt. */
let boxes=Promise.resolve();
/* `text` ist reiner Text oder {html} für gegliederte Inhalte. */
const box=(title,text,yes,look)=>boxes=boxes.then(()=>ask(title,text,yes,look));
function ask(title,text,yes,look='bad'){ return new Promise(res=>{ const d=$('#ask');
  d.innerHTML=`<h2 id="ask-t">${esc(title)}</h2><div class="dc" id="ask-d">${text.html??`<p>${esc(text)}</p>`}</div><div class="df"><button autofocus data-r="">${yes?'Abbrechen':'Schließen'}</button>${yes?`<button class="${look}" data-r="1">${esc(yes)}</button>`:''}</div>`;
  d.onclick=e=>{const b=e.target.closest('[data-r]'); if(b)d.close(b.dataset.r)}; d.returnValue=''; d.onclose=()=>res(d.returnValue==='1'); d.showModal() }) }
const err=(n,m)=>{ $(`[data-e="${n}"]`,$('#dlg')).textContent=m; return false };
const REQ=' <b style="color:var(--bad)" title="Pflichtfeld">*</b>';
const field=(n,l,inp,req=1)=>`<label class="f"><span>${l}${req?REQ:''}</span>${inp}<div class="err" role="alert" data-e="${n}"></div></label>`;
const opts=(o,v)=>Object.entries(o).map(([k,t])=>`<option value="${esc(k)}"${String(v)===k?' selected':''}>${esc(t)}</option>`).join('');
const chip=(n,v,t,on)=>`<label><input type="checkbox" name="${n}" value="${esc(v)}"${on?' checked':''}>${esc(t)}</label>`;
/* `look` 'bar' reiht alle Tasten zu einer einzeiligen Leiste. */
const chips=(n,list,on,look='')=>`<div class="chips ${look}" id="c-${n}">${list.map(([v,t])=>chip(n,v,t,on.includes(v))).join('')}</div>`;
const group=(l,body)=>`<div class="f" role="group" aria-label="${l.replace(/<.*/,'').trim()}"><span>${l}</span>${body}</div>`;
/* Ob gerade dieses Formular offen ist: Während es speichert, lässt es sich schließen und ein anderes öffnen. */
const shown=form=>!!form?.isConnected&&$('#dlg').open;
/* Ein Formular im Dialog. `save` und `del` melden mit true, dass der Dialog fertig ist. Ohne `save` gibt es nur „Schließen“. */
function dialog({title,body,save,yes='Speichern',more,del,delText,back,init,wide}){ const d=$('#dlg'); let running=false;
  d.className=wide?'wide':''; d.innerHTML=`<form novalidate><h2 id="dlg-t">${esc(title)}</h2><div class="dc">${body}</div><div class="df">${del?`<button type="button" class="del" id="d-del">${BIN}${esc(delText)}</button>`:''}${back?'<button type="button" id="d-back">Zurück</button>':''}<span class="grow"></span><button type="button" id="d-no">${save?'Abbrechen':'Schließen'}</button>${more?'<button type="button" id="d-more">Speichern und nächster</button>':''}${save?`<button class="main">${esc(yes)}</button>`:''}</div></form><div class="toast" role="status"></div>`;
  const f=$('form',d), once=(job,next=()=>d.close())=>{ if(running)return; running=true;
    return sent=(async()=>{ try{ const done=await job(), here=shown(f); if(done==='open'||!done&&here)undone++; if(done&&here)next(); return done }finally{ running=false } })() };
  const run=again=>once(async()=>{ $$('.err',f).forEach(e=>e.textContent=''); const done=await save(new FormData(f));
    if(!done&&shown(f))$$('.err',f).find(e=>e.textContent)?.parentElement.querySelector('input,select')?.focus(); return done },again?more:undefined);
  f.addEventListener('input',e=>{const x=e.target.closest('.f')?.querySelector('.err');if(x)x.textContent=''}); f.onsubmit=e=>{e.preventDefault();if(save)run(false)};
  $('#d-no').onclick=()=>d.close(); if(more)$('#d-more').onclick=()=>run(true); if(back)$('#d-back').onclick=()=>running||back(); if(del)$('#d-del').onclick=()=>once(del);
  /* Screenreader melden nur, was sich im sichtbaren Dialog ändert. */
  if(said)setTimeout(say,100); if(!d.open)d.showModal(); init?.(f,once); const a=$('[autofocus]',f)||$('button.main',f)||$('#d-no'); a.focus(); a.select?.() }
/* Merkmale zum Ankreuzen; neue entstehen, sobald sie gespeichert werden. */
const marksField=(label,on,other=[],info='')=>group(label,`${chips('marks',S.marks.filter(m=>!other.includes(m)).map(m=>[m,m]),on)}<button type="button" class="quiet" id="mknew" style="padding:0">+ Neues Merkmal</button>${info}`);
function marksInit(f){ $('#mknew').onclick=e=>{ e.target.outerHTML='<div class="row" style="margin-top:6px"><input id="mkn" autocomplete="off" placeholder="z. B. Schulsanitäter" aria-label="Neues Merkmal" style="width:220px"><button type="button" id="mka">Hinzufügen</button></div>'; $('#mkn').focus();
  const add=()=>{ const v=$('#mkn').value.trim().replace(/\s+/g,' '); if(!v)return; const same=$$('[name=marks]',f).find(i=>i.value.toLowerCase()===v.toLowerCase()); if(same)same.checked=true; else $('#c-marks').insertAdjacentHTML('beforeend',chip('marks',v,v,true)); $('#mkn').value=''; $('#mkn').focus() };
  $('#mka').onclick=add; $('#mkn').onkeydown=e=>{ if(e.key==='Enter'){e.preventDefault();add()} } } }
/* Ein getippter, aber nicht hinzugefügter Name soll nicht still verloren gehen. */
const pendingMark=()=>{ if($('#mkn')?.value.trim())$('#mka').click() };

function studentDlg(k){ const p=P(),y=p.year,s=k?S.students[k]:{first:'',last:'',gender:''},r=k?S.years[y][k]:{grade:U.lastGrade||'',group:'',status:'active',marks:[],other:[]};
  const input=(id,first,last,gender,grade,group,status,marks,part)=>({student:{id,first,last,gender,grade:+grade,group,status,marks,period:p.id,participates:part}});
  /* Die Teilnahme gilt nur für die offene Periode; auf andere des Schuljahres hinweisen. */
  const elsewhere=()=>{ const l=S.periods.filter(q=>q.year===y&&q.id!==p.id&&q.end>=p.start).map(q=>`„${q.name}“`); return !k&&l.length?` In ${l.join(' und ')} bei Bedarf eigens ankreuzen.`:'' };
  dialog({title:k?full(k):'Schüler aufnehmen',more:k?null:()=>studentDlg(),
  body:`<div class="two">${field('first','Vorname',`<input name="first" autofocus autocomplete="off" value="${esc(s.first)}">`)}${field('last','Nachname',`<input name="last" autocomplete="off" value="${esc(s.last)}">`)}</div><div id="twin" role="status"></div>
  <div class="two">${field('grade','Klasse',`<select name="grade"><option value="">Bitte wählen</option>${opts(GRADES,r.grade)}</select>`)}${field('gender','Geschlecht',`<select name="gender"${k?' disabled title="Das Geschlecht lässt sich nach dem Aufnehmen nicht mehr ändern."':''}><option value="">Bitte wählen</option>${opts(GEN[s.gender]||!s.gender?GEN:{...GEN,[s.gender]:s.gender},s.gender)}</select>`)}</div>
  ${field('group','Stammgruppe',`<input name="group" list="hl" autocomplete="off" placeholder="z. B. Koalas" value="${esc(r.group)}"><datalist id="hl">${homes(y).map(g=>`<option value="${esc(g)}"></option>`).join('')}</datalist>`,0)}
  ${marksField('Merkmale',r.marks,r.other,r.other.length?`<p class="mut">Hat einen anderen Wert als Ja oder Nein und bleibt unverändert: ${esc(r.other.join(', '))}</p>`:'')}
  ${k?field('status',`Status im Schuljahr ${yl(y)}`,`<select name="status">${opts(STAT,r.status)}</select>`,0):''}
  <label class="ck"><input type="checkbox" name="part"${!k||p.part.includes(k)?' checked':''}>Nimmt an „${esc(p.name)} ${yl(y)}“ teil</label>${k?'<p class="mut" id="d-hint" role="status"></p>':''}`,
  init:(f,once)=>{ marksInit(f);
    /* Der Status ändert die Teilnahme nicht von selbst; der Hinweis verhindert Überraschungen. */
    if(k){ const hint=()=>$('#d-hint').textContent=f.status.value!=='active'&&f.part.checked?`Der Schüler ist ${STAT[f.status.value]}, wird in dieser Periode aber weiter verteilt. Zum Herausnehmen das Häkchen entfernen.`:f.status.value==='active'&&r.status!=='active'&&!f.part.checked?'Der Schüler ist aktiv, nimmt an dieser Periode aber noch nicht teil.':''; f.status.onchange=f.part.onchange=hint; return hint() }
    /* Mehrere Schüler können gleich heißen: alle zeigen, damit niemand die falsche Vorgeschichte bekommt. */
    const twin=()=>{ const n=(f.first.value.trim()+' '+f.last.value.trim()).toLowerCase(), all=Object.keys(S.students).filter(q=>full(q).toLowerCase()===n), tell=apart(all);
      $('#twin').innerHTML=all.map(t=>`<div class="note warn"><span class="grow">${esc(full(t))} ${S.years[y][t]?'gibt es in diesem Schuljahr schon':'war schon einmal erfasst'}: ${esc(tell(t))}</span>${S.years[y][t]?'':`<button type="button" data-reuse="${esc(t)}">Wieder aufnehmen</button>`}</div>`).join('');
      for(const b of $$('[data-reuse]',f))b.onclick=()=>once(async()=>{ const t=b.dataset.reuse; if(!f.grade.value){ err('grade','Bitte die Klasse wählen.'); f.grade.focus(); return false } const q=S.students[t]; return save('save_student',input(t,q.first,q.last,q.gender,f.grade.value,f.group.value,'active',null,f.part.checked),full(t)+' wurde wieder aufgenommen.') }) };
    f.first.oninput=f.last.oninput=twin },
  save:async()=>{ pendingMark(); const v=new FormData($('#dlg form')), first=v.get('first').trim(), last=v.get('last').trim(), gender=k?s.gender:v.get('gender'); let ok=true;
    if(!first)ok=err('first','Bitte den Vornamen eingeben.'); if(!last)ok=err('last','Bitte den Nachnamen eingeben.'); if(!v.get('grade'))ok=err('grade','Bitte die Klasse wählen.'); if(!gender)ok=err('gender','Bitte das Geschlecht wählen.'); if(!ok)return false;
    U.lastGrade=v.get('grade'); return save('save_student',input(k||null,first,last,gender,v.get('grade'),v.get('group'),v.get('status')||'active',v.getAll('marks'),!!v.get('part')),`${first} ${last} wurde gespeichert.${elsewhere()}`) },
  del:k&&(()=>save('remove_student',{student:k,year:y},full(k)+' wurde entfernt.',{title:`${full(k)} aus dem Schuljahr ${yl(y)} entfernen?`,yes:'Entfernen',text:l=>l.students?'Der Schüler kommt sonst nirgends vor und wird ganz gelöscht.':years(k).length>1?'Andere Schuljahre bleiben erhalten.':'Sein Name bleibt gespeichert, solange eine Verteilung darauf verweist.'})),delText:'Aus Schuljahr entfernen' }) }

/* ---------- Kurse ---------- */
const capValue=(v,min)=>v.trim()===''?null:/^\d+$/.test(v.trim())&&+v>=min&&+v<=1e9?+v:NaN;
function courseDlg(c){ const p=P(),v=c?S.courses[c]:{name:'',lead:''};
  dialog({title:c?v.name:'Neuer Kurs',body:`${field('name','Name',`<input name="name" autofocus autocomplete="off"${c?'':' list="cl"'} value="${esc(v.name)}">${c?'':`<datalist id="cl">${Object.values(S.courses).map(q=>`<option value="${esc(q.name)}"></option>`).join('')}</datalist>`}`)}
  ${field('lead','Leitung',`<input name="lead" autocomplete="off" value="${esc(v.lead)}">`,0)}${c?'':'<p class="mut" id="known" role="status"></p>'}
  ${c?'<p class="mut">Name und Leitung gelten für alle Perioden mit diesem Kurs.</p>':`${group('An welchen Tagen?'+REQ,`${chips('days',p.days.map(d=>[d,DAY[d]]),p.days.length===1?p.days:[])}<div class="err" role="alert" data-e="days"></div>`)}${field('cap','Plätze je Tag',`<input name="cap" inputmode="numeric" autocomplete="off" value="20" style="width:120px">`)}<p class="mut">Klassen und weitere Bedingungen legen Sie danach mit einem Klick auf den Tag fest.</p>`}`,
  /* Einen Kurs gibt es nur einmal. Seine Leitung zeigen, damit sie niemand unbemerkt überall ändert. */
  init:f=>{ if(c)return; let filled=''; const u=()=>{ const n=f.name.value.trim().toLowerCase(), q=Object.values(S.courses).find(q=>q.name.toLowerCase()===n);
      if(f.lead.value===filled)f.lead.value=filled=q?.lead||''; const lead=f.lead.value.trim();
      $('#known').textContent=!q?'':`${q.name} gibt es schon. ${lead&&lead!==q.lead?`Achtung: Die Leitung ändert sich damit in allen Perioden${q.lead?` von ${q.lead}`:''} zu ${lead}.`:'Name und Leitung gelten für alle Perioden mit diesem Kurs.'}` }; f.addEventListener('input',u); u() },
  save:async d=>{ const name=d.get('name').trim(), days=d.getAll('days').map(Number), cap=c?null:capValue(d.get('cap'),1); let ok=true;
    if(!name)ok=err('name','Bitte einen Namen eingeben.'); if(!c&&!days.length)ok=err('days','Bitte mindestens einen Tag wählen.'); if(!c&&!cap)ok=err('cap','Bitte eine ganze Zahl ab 1 eingeben.'); if(!ok)return false;
    return save('save_course',{course:{id:c||null,name,lead:d.get('lead'),period:p.id,days,cap}},name+' wurde gespeichert.') },
  del:c&&(()=>save('remove_course',{period:p.id,course:c},v.name+' wurde entfernt.',{title:`${v.name} aus dieser Periode entfernen?`,yes:'Entfernen',text:l=>l.courses?'Der Kurs wird sonst nirgends angeboten und mit seiner Leitung ganz gelöscht.':'Der Kurs selbst bleibt erhalten.'})),delText:'Aus Periode entfernen' }) }

function offerDlg(c,day,id){ const p=P(),o=p.offers.find(o=>o.id===id),t=o||p.offers.find(o=>o.course===c),v={cap:t?t.cap:20,grades:t?.grades||[],genders:t?.genders||[],marks:t?.marks||[]},name=o?cname(o):S.courses[c].name,title=`${name} am ${DAY[day]}`;
  const FOR={'':'Alle',female:'Nur Schülerinnen (weiblich)',male:'Nur Schüler (männlich)'}, key=v.genders.length===1&&FOR[v.genders[0]]?v.genders[0]:v.genders.length?'*':''; if(key==='*')FOR['*']='Nur '+v.genders.map(g=>GEN[g]||g).join(', ');
  dialog({title,yes:o?'Speichern':'Anbieten',body:`${field('cap','Plätze',`<input name="cap" inputmode="numeric" autocomplete="off" autofocus value="${v.cap??''}" placeholder="unbegrenzt" style="width:130px">`,0)}
  ${group('Für welche Klassen? <span class="mut">Ohne Auswahl für alle.</span>',chips('grades',Object.keys(GRADES).map(g=>[+g,g]),v.grades,'bar'))}
  ${field('gender','Für wen?',`<select name="gender">${opts(FOR,key)}</select>`,0)}
  ${marksField('Nur mit diesen Merkmalen',v.marks,[],o?.other.length?`<p class="mut">Außerdem gilt unverändert: ${esc(o.other.join(', '))}</p>`:'')}`,
  init:marksInit,
  save:async()=>{ pendingMark(); const d=new FormData($('#dlg form')), cap=capValue(d.get('cap'),0), g=d.get('gender'); if(Number.isNaN(cap))return err('cap','Bitte eine ganze Zahl eingeben oder das Feld leer lassen.');
    return save('save_offer',{offer:{id:o?.id||null,course:c,period:p.id,day,cap,grades:d.getAll('grades').map(Number),genders:g==='*'?v.genders:g?[g]:[],marks:d.getAll('marks')}},title+' wurde gespeichert.') },
  del:o&&(()=>save('delete_offer',{offer:o.id},title+' wurde gestrichen.',{title:title+' streichen?',yes:'Streichen'})),delText:`Kurs am ${DAY[day]} streichen` }) }

/* ---------- Perioden und Schuljahre ---------- */
/* Eigenes Datumsfeld: `type=date` zeigt je nach System Monat und Tag vertauscht und das
   heutige Datum wie eine Eingabe. Liefert JJJJ-MM-TT oder ''; ob es den Tag gibt, prüft der Kern. */
const iso=t=>{ const m=t.trim().match(/^(\d{1,2})\.\s*(\d{1,2})\.\s*(\d{4}|\d{2})$/)||t.trim().match(/^(\d{2})(\d{2})(\d{4}|\d{2})$/); return m?`${m[3].length===2?'20'+m[3]:m[3]}-${m[2].padStart(2,'0')}-${m[1].padStart(2,'0')}`:'' };
const dateField=(n,l,v)=>`<div class="f"><label for="date-${n}">${l}${REQ}</label><div class="cb"><input id="date-${n}" name="${n}" data-date="${l}" inputmode="numeric" autocomplete="off" placeholder="TT.MM.JJJJ" aria-describedby="date-${n}-tip date-${n}-err" value="${v?esc(de(v)):''}"><button type="button" class="x" tabindex="-1" data-cal="${n}" aria-haspopup="dialog" title="Kalender öffnen (Pfeil nach unten)" aria-label="${l}: Kalender öffnen">${CALENDAR}</button><span class="say" id="date-${n}-tip">Pfeil nach unten öffnet den Kalender.</span></div><div class="err" role="alert" id="date-${n}-err" data-e="${n}"></div></div>`;
const dateOf=(n,v,what)=>{ if(!v.trim())return err(n,`Bitte ${what} angeben.`)||''; return iso(v)||err(n,'Bitte als Tag.Monat.Jahr eingeben, etwa 01.09.2026 oder 010926.')||'' };
/* Gerechnet wird in UTC, damit die Zeitumstellung keinen Tag verschiebt. */
const dayText=d=>d.toISOString().slice(0,10), dayOf=v=>{ const d=new Date(v+'T00:00:00Z'); return isNaN(d)||dayText(d)!==v?null:d }, longDate=(d,more)=>d.toLocaleDateString('de-DE',{timeZone:'UTC',month:'long',year:'numeric',...more});
/* Kalender zu den Datumsfeldern eines Formulars. Er hängt am Formular und nicht am Feld, sonst schnitte ihn der scrollende Inhalt ab. */
function calendars(f){ let cal,inp,at;
  const close=()=>{ const c=cal; if(!c)return; cal=null; if(c.contains(document.activeElement))inp.focus({preventScroll:true}); c.remove() };
  /* Der eigene Schalter schließt erst beim Klick, sonst öffnete der Klick gleich wieder. */
  const leave=to=>{ if(cal&&to&&!cal.contains(to)&&to.closest('[data-cal]')?.dataset.cal!==inp.name)close() };
  const pick=day=>{ inp.value=de(day); close(); inp.dispatchEvent(new Event('input',{bubbles:true})) };
  const open=field=>{ close(); inp=field; const chosen=iso(inp.value), today=stamp().slice(0,10); at=dayOf(chosen)||dayOf(iso(f.start.value))||dayOf(today);
    cal=document.createElement('div'); cal.className='cal'; cal.tabIndex=-1; cal.setAttribute('role','dialog'); cal.setAttribute('aria-label',inp.dataset.date+': Datum wählen');
    cal.innerHTML=`<div class="row"><button type="button" data-m="-1" aria-label="Voriger Monat">‹</button><b class="grow" aria-live="polite"></b><button type="button" data-m="1" aria-label="Nächster Monat">›</button></div><div class="week" aria-hidden="true">${DAY.slice(1).map(d=>`<span>${d.slice(0,2)}</span>`).join('')}</div><div class="week month"></div>`;
    const draw=()=>{ const last=new Date(at), title=longDate(at), now=dayText(at); last.setUTCMonth(at.getUTCMonth()+1,0); if($('b',cal).textContent!==title)$('b',cal).textContent=title;
      $('.month',cal).innerHTML=Array.from({length:last.getUTCDate()},(_,i)=>{ const d=new Date(at); d.setUTCDate(i+1); const t=dayText(d); return`<button type="button" data-t="${t}" tabindex="${t===now?0:-1}" aria-pressed="${t===chosen}"${t===today?' aria-current="date"':''} aria-label="${longDate(d,{weekday:'long',day:'numeric'})}"${i?'':` style="grid-column:${(d.getUTCDay()+6)%7+1}"`}>${i+1}</button>` }).join('') };
    const focusDay=()=>$('[tabindex="0"]',cal).focus({preventScroll:true});
    /* Gibt es den Tag im anderen Monat nicht, gilt dessen letzter. */
    const move=(days,months=0)=>{ const to=new Date(at); to.setUTCMonth(to.getUTCMonth()+months); if(to.getUTCDate()!==at.getUTCDate())to.setUTCDate(0); to.setUTCDate(to.getUTCDate()+days); if(to.getUTCFullYear()<1||to.getUTCFullYear()>9999)return; at=to; draw() };
    cal.onclick=e=>{ const b=e.target.closest('button'); if(b?.dataset.m)move(0,+b.dataset.m); else if(b)pick(b.dataset.t) };
    cal.onkeydown=e=>{ const nav=e.target.closest('[data-m]'), week=(at.getUTCDay()+6)%7, days={ArrowLeft:-1,ArrowRight:1,ArrowUp:-7,ArrowDown:7,Home:-week,End:6-week}[e.key], months={PageUp:-1,PageDown:1}[e.key];
      if(e.key==='Escape')close();
      else if(e.key==='Tab'){ const all=[...$$('[data-m]',cal),$('[tabindex="0"]',cal)], i=all.indexOf(document.activeElement); all[(Math.max(i,0)+(e.shiftKey?-1:1)+all.length)%all.length].focus() }
      else if(months||days!==undefined&&!nav){ move(days||0,months); focusDay() }
      /* Schon beim Drücken, sonst träfe der Rest des Tastendrucks das Feld und schickte das Formular ab. */
      else if(e.key==='Enter'&&!nav){ if(!e.repeat&&e.target.dataset.t)pick(e.target.dataset.t) }
      else return; e.preventDefault(); e.stopPropagation() };
    cal.addEventListener('focusout',e=>leave(e.relatedTarget));
    f.append(cal); draw(); const r=inp.getBoundingClientRect(); cal.style.left=Math.max(8,Math.min(r.left,innerWidth-cal.offsetWidth-8))+'px'; cal.style.top=Math.max(8,Math.min(r.bottom+4,innerHeight-cal.offsetHeight-8))+'px';
    addEventListener('resize',close,{once:true}); focusDay() };
  for(const b of $$('[data-cal]',f))b.onclick=()=>{ const own=f[b.dataset.cal]; if(cal&&inp===own){ close(); own.focus() }else open(own) };
  for(const i of $$('[data-date]',f)){ i.onblur=()=>{ const v=iso(i.value); if(v)i.value=de(v) }; i.onkeydown=e=>{ if(e.key==='ArrowDown'){ e.preventDefault(); open(i) } } }
  f.addEventListener('pointerdown',e=>leave(e.target)); $('.dc',f).addEventListener('scroll',close) }
const newest=()=>[...S.periods].sort((a,b)=>cmp(b.start,a.start));
/* `keep` stellt die Eingaben wieder her, wenn man aus der Schülerübernahme zurückkommt. */
/* Punkte für den 2. Wunsch. Andere gespeicherte Werte stehen zusätzlich in der Liste, damit sie erhalten bleiben. */
const HALF='1/2', SECOND={'1':'genauso viel wie der 1. Wunsch (1)','3/4':'drei Viertel (3/4)',[HALF]:'halb so viel (1/2, üblich)','1/4':'ein Viertel (1/4)'};
const secondOf=p=>p?.points[1]||HALF, secondFor=v=>opts(SECOND,v)+(v in SECOND?'':opts({[v]:v},v));
function periodDlg(p,keep){ const src=newest(), v=keep||(p?{...p,wishes:p.max,second:secondOf(p)}:{name:'',start:'',end:'',days:src[0]?.days||[1,3,5],wishes:src[0]?.max||2,second:secondOf(src[0]),source:src[0]?.id||''}), chipsFor=on=>[...new Set([1,2,3,4,5,...on])].sort().map(d=>chip('days',d,DAY[d],on.includes(d))).join(''), wishesFor=n=>opts({1:'1 Wunsch',2:'2 Wünsche (üblich)',3:'3 Wünsche',...(n>3?{[n]:n+' Wünsche'}:{})},n);
  dialog({title:p?'Periode bearbeiten':'Neue Periode',yes:p?'Speichern':'Anlegen',body:`${field('name','Name',`<input name="name" autofocus autocomplete="off" placeholder="z. B. Herbst" value="${esc(v.name)}">`)}
  <div class="two">${dateField('start','Beginn',v.start)}${dateField('end','Ende',v.end)}</div><p class="mut" id="yr" role="status">${p?`Schuljahr ${yl(p.year)}`:''}</p>
  ${p||!src.length?'':field('source','Kurse übernehmen aus',`<select name="source"><option value="">Keine, ich beginne neu</option>${src.map(q=>`<option value="${esc(q.id)}"${q.id===v.source?' selected':''}>${esc(q.name)} ${yl(q.year)}</option>`).join('')}</select>`,0)}
  ${group('Kurstage'+REQ,`<div class="chips" id="c-days">${chipsFor(v.days)}</div><div class="err" role="alert" data-e="days"></div>`)}
  ${field('wishes','Wünsche je Tag',`<select name="wishes">${wishesFor(v.wishes)}</select>`,0)}
  <div id="sec"${v.wishes>1?'':' hidden'}>${field('second','Der 2. Wunsch zählt',`<select name="second">${secondFor(v.second)}</select>`,0)}<p id="more" class="mut" role="status"></p></div><p id="drop" class="mut" role="status"></p>`,
  init:f=>{ let asked=0; const u=async()=>{ const mine=++asked, q=f.source&&S.periods.find(q=>q.id===f.source.value), on=$$('[name=days]:checked',f).map(i=>+i.value), n=q?q.offers.filter(o=>!on.includes(o.day)).length:0, wishes=+f.wishes.value, second=f.second.value, other=q?[on.join()!==q.days.join()&&'Kurstage',wishes!==q.max&&'Wünsche je Tag',wishes>1&&second!==secondOf(q)&&'Punkte'].filter(Boolean):[];
      $('#sec').hidden=wishes<2;
      $('#drop').textContent=[other.length&&`Anders als in ${quoted([q])}: ${other.join(', ').replace(/, (?=[^,]*$)/,' und ')}.`,n&&`${pl(n,'Kursangebot fällt','Kursangebote fallen')} weg, weil der Tag nicht gewählt ist.`,p?.result&&!p.result.stale&&(wishes!==p.max||wishes>1&&second!==secondOf(p))&&'Die fertige Verteilung dieser Periode ist nach dem Speichern veraltet. Verteilen Sie danach neu.'].filter(Boolean).join(' ');
      const points=wishes>2?await core('wish_points',{wishes,second,known:(p||q)?.points||[]}):[]; if(!f.isConnected)return;
      if(mine===asked)$('#more').textContent=points.slice(2).map((t,i)=>`${i+3}. Wunsch: ${t}`).join(', ');
      if(!p){ const text=f.start.value, start=iso(text), y=start&&await core('school_year',{start}); if(f.isConnected&&f.start.value===text)$('#yr').textContent=y?`Gehört zum Schuljahr ${yl(y)}.`:'' } }; if(f.source)f.source.onchange=()=>{ const q=S.periods.find(q=>q.id===f.source.value); if(q){ $('#c-days').innerHTML=chipsFor(q.days); f.wishes.innerHTML=wishesFor(q.max); f.second.innerHTML=secondFor(secondOf(q)) } u() };
      f.addEventListener('input',u); calendars(f); u() },
  save:async d=>{ const x={id:p?.id||null,name:d.get('name').trim(),start:dateOf('start',d.get('start'),'den Beginn'),end:dateOf('end',d.get('end'),'das Ende'),days:d.getAll('days').map(Number),wishes:+d.get('wishes'),second:d.get('second'),source:d.get('source')||null,students:[]}; let ok=!!(x.start&&x.end);
    if(!x.name)ok=err('name','Bitte einen Namen eingeben.'); if(!x.days.length)ok=err('days','Bitte mindestens einen Tag wählen.'); if(!ok)return false;
    if(p)return save('save_period',{period:x},'Die Periode wurde gespeichert.');
    /* Wer das Formular inzwischen geschlossen hat, will nichts mehr anlegen. */
    const form=$('#dlg form'), mine=epoch;
    let plan; try{ plan=await core('plan_period',{period:x}) }catch(e){ if(!shown(form))trouble(e); else if(!fieldError(e,form))await failed(e); return false }
    if(!shown(form))return false; if(plan.rows.length){ takeDlg(x,plan,mine); return 'open' } return newPeriod(x,plan.year,mine) },
  del:p&&(()=>save('delete_period',{period:p.id},'Die Periode wurde gelöscht.',{title:`${p.name} ${yl(p.year)} löschen?`,yes:'Löschen',text:l=>`Die Kursangebote und Listen dieser Periode werden gelöscht. ${l.students?`${pl(l.students,'bereits entfernter Schüler steht','bereits entfernte Schüler stehen')} nur noch in dieser Verteilung und ${l.students===1?'wird':'werden'} ganz gelöscht. Alle anderen Schüler bleiben erhalten.`:'Die Schüler bleiben erhalten.'}`})),delText:'Periode löschen' }) }
/* Löschen umfasst immer das ganze Schuljahr, damit ein Abbruch nichts halb Gelöschtes hinterlässt. */
function yearsDlg(){ const list=Object.keys(S.years).map(Number).sort((a,b)=>b-a);
  dialog({title:'Schuljahre verwalten',body:`<ul class="years">${list.map(y=>{ const n=S.periods.filter(p=>p.year===y).length; return`<li><span class="grow"><b>${yl(y)}</b><small>${n?pl(n,'Periode','Perioden'):'keine Periode'}, ${Object.keys(S.years[y]).length} Schüler</small></span><button type="button" class="del" data-act="dely" data-v="${y}" aria-label="Schuljahr ${yl(y)} löschen">${BIN}Löschen</button></li>` }).join('')}</ul>`,
  /* Der auslösende Schalter wird beim Löschen neu gezeichnet. */
  init:()=>$('#dlg').addEventListener('close',()=>($('[data-act=years]')||$('#main button'))?.focus(),{once:true}) }) }
/* ---------- Sicherung ---------- */
/* ---------- Darstellung ---------- */
/* Hell und Dunkel gelten sofort. Ob das System dunkel ist, sagt das Programm: beim Start auf Nachfrage, danach ruft es `systemTheme` auf. `style.css` richtet sich nach `data-theme`.
   Der Schalter oben rechts legt immer Hell oder Dunkel fest, „System“ gibt es nur in den Einstellungen. */
const THEME={system:'System',light:'Hell',dark:'Dunkel'}, root=document.documentElement; let theme, systemDark, themes=Promise.resolve(), unsaved=0;
const isDark=()=>theme==='system'?!!systemDark:theme==='dark';
function systemTheme(dark){ systemDark=dark; if(theme)showTheme() }
function showTheme(){ const dark=isDark(); root.dataset.theme=dark?'dark':'light'; const b=$('#theme'), to=dark?'hellen':'dunklen'; b.innerHTML=dark?SUN:MOON; b.title=`Zur ${to} Darstellung wechseln`; b.setAttribute('aria-label',b.title); b.hidden=false;
  for(const x of $$('#dlg [data-act=look]'))x.setAttribute('aria-pressed',x.dataset.v===theme) }
/* Nacheinander, damit nach schnellen Klicks der letzte gespeichert ist. */
function setTheme(to){ theme=to; showTheme(); unsaved++; themes=themes.then(()=>invoke('set_theme',{theme:to})).catch(e=>{ trouble(e); box('Nicht gespeichert',e?.message||String(e),'') }).finally(()=>unsaved--) }
/* Eine Meldung, die vor der Antwort kam, ist neuer als diese. */
invoke('shown_theme').catch(e=>{ trouble(e); return {theme:'system',dark:false} }).then(r=>{ theme=r.theme; systemDark??=r.dark; showTheme() });
/* ---------- Einstellungen ---------- */
/* Links die Bereiche, rechts der gewählte. Ein Bereich lädt seine Liste erst, wenn man ihn öffnet: So erscheint ein Fehler dort, wo er hingehört, und `claude` und `codex` starten nicht unnötig. */
const AREAS={look:'Darstellung',data:'Daten',agents:'KI-Agenten'};
/* Je Bereich der Befehl, der seine Liste holt, und wer sie zeichnet. Das `ul` heißt wie der Befehl. */
const LISTS={data:['copies',copyList],agents:['agents',agentList]}, listCall={}; let openedAreas=new Set(), areaVisit={};
/* Es zählt nur die letzte Anfrage, und nur im Dialog, der sie gestellt hat. */
async function loadList(id){ const [name,show]=LISTS[id], ul=$('#'+name), mine=listCall[id]={}, current=()=>ul?.isConnected&&listCall[id]===mine; if(!ul)return;
  try{ const list=await core(name); if(current())redrawList(id,ul,()=>show(list)) }catch(e){ trouble(e); if(current())redrawList(id,ul,()=>listFailed(id,ul,e)) } }
/* Stand der Fokus in der Liste, steht er danach auf demselben Schalter. Gibt es ihn nicht mehr, auf der Auswahl des Bereichs. */
function redrawList(id,ul,draw){ const a=document.activeElement, inside=ul.contains(a), key=b=>b.dataset.act+' '+b.dataset.v; draw(); if(inside)($$('button',ul).find(b=>key(b)===key(a))||$(`#dlg [data-act=area][data-v="${id}"]`)).focus() }
/* Der Fehler steht in seinem Bereich, statt einen anderen mit einer Meldung zu unterbrechen. */
function listFailed(id,ul,e){ if(id==='data')copyInfo('');
  ul.innerHTML=`<li><span class="grow" role="alert"><b>Die Liste ließ sich nicht laden</b><small>${esc(e?.message||String(e))}</small></span><button type="button" data-act="relist" data-v="${id}">Erneut versuchen</button></li>` }
/* Nach einer Änderung: `list` ist der neue Stand für das `ul`, von dem sie ausging. In einem inzwischen neu geöffneten Dialog lädt ein schon gezeigter Bereich neu. */
function changedList(id,ul,list){ if(!ul.isConnected){ if(openedAreas.has(id))loadList(id); return } listCall[id]={}; LISTS[id][1](list) }
function settingsDlg(){ allCopies=false; openedAreas=new Set();
  const areas={look:lookArea(),...(START.examples?{}:{data:dataArea()}),agents:agentArea()}, ids=Object.keys(areas);
  dialog({title:'Einstellungen',wide:true,body:`<nav class="areas" aria-label="Bereiche">${ids.map((id,i)=>`<button type="button" data-act="area" data-v="${id}"${i?'':' autofocus'}>${AREAS[id]}</button>`).join('')}</nav>${ids.map(id=>`<div class="area" data-area="${id}">${areas[id]}</div>`).join('')}`,
  init:()=>{ $('#dlg').addEventListener('close',()=>$('[data-act=settings]')?.focus(),{once:true}); showArea(ids[0]) } }) }
/* `areaVisit` wechselt, sobald man einen Bereich verlässt. */
function showArea(id){ if($(`#dlg [data-area="${id}"]`).hidden)areaVisit={}; for(const b of $$('#dlg [data-act=area]'))b.dataset.v===id?b.setAttribute('aria-current','true'):b.removeAttribute('aria-current'); for(const x of $$('#dlg .area'))x.hidden=x.dataset.area!==id;
  if(LISTS[id]&&!START.examples&&!openedAreas.has(id)){ openedAreas.add(id); loadList(id) } }
function lookArea(){ return`<section aria-labelledby="set-th"><h3 id="set-th">Darstellung</h3><div class="seg" role="group" aria-labelledby="set-th">${Object.entries(THEME).map(([k,t])=>`<button type="button" data-act="look" data-v="${k}" aria-pressed="${k===theme}">${t}</button>`).join('')}</div><p class="mut">„System“ folgt der Einstellung dieses Rechners. Gedruckt wird immer hell.</p></section>` }
const SEARCHING='<li class="mut" role="status">Installierte Programme werden gesucht …</li>';
function agentArea(){ return`<section aria-labelledby="set-ag"><h3 id="set-ag">KI-Agenten</h3>${START.examples?'<p class="mut">Mit Beispieldaten lassen sich keine KI-Agenten einrichten.</p>':`<p class="mut">Ein KI-Programm auf diesem Rechner kann die Planung auswerten, ändern und verteilen.</p><div class="note warn" id="privacy" hidden></div>
  <ul class="years" id="agents">${SEARCHING}</ul>`}</section>` }
/* Ist die Planung nur gerade nicht erreichbar, ließe sich nichts einspielen. */
const mayRestore=()=>!!S||!START.error||START.damaged;
function dataArea(){ const row=(title,text,button)=>`<li><span class="grow"><b>${title}</b><small>${text}</small></span>${button}</li>`;
  return`<section aria-labelledby="set-da"><h3 id="set-da">Planung und Sicherung</h3><ul class="years">${row('Speicherort',`<span class="where">${esc(START.file||'')}</span>`,'<button type="button" data-act="folder">Ordner öffnen</button>')}
  ${S?row('Sicherung speichern','Enthält Schülerdaten, unverschlüsselt. Am besten auf USB-Stick oder Netzlaufwerk.','<button type="button" data-act="savebackup">Speichern …</button>'):''}
  ${mayRestore()?row('Sicherung einspielen','Vorher sehen Sie, was sie enthält.','<button type="button" data-act="restore">Auswählen …</button>'):''}</ul></section>
  <section aria-labelledby="set-co"><h3 id="set-co" tabindex="-1">Automatische Kopien</h3><p class="mut" id="co-info" role="status">Kopien werden gesucht …</p><ul class="years" id="copies" aria-labelledby="set-co"></ul></section>` }
/* Nur Neues eintragen, sonst lesen Vorlesehilfen den Text nach jedem Löschen noch einmal vor. */
function copyInfo(text){ const p=$('#co-info'); if(p&&p.textContent!==text)p.textContent=text }
/* KI-Agenten können Dutzende hinterlassen; zuerst erscheinen nur die neuesten. */
const COPIES=3, when=c=>new Date(c.written).toLocaleString('de-DE',{day:'2-digit',month:'2-digit',year:'numeric',hour:'2-digit',minute:'2-digit'})+' Uhr'; let copies=[], allCopies=false;
function copyList(list){ copies=list; const ul=$('#copies'); if(!ul)return; const shown=allCopies?list:list.slice(0,COPIES);
  copyInfo(list.length?'Mittagsband legt sie an, bevor eine Sicherung oder ein KI-Agent Daten ersetzt. Sie sind unverschlüsselt, können inzwischen gelöschte Schüler enthalten und bleiben, bis Sie sie löschen.':'Noch keine Kopien. Mittagsband legt eine an, bevor eine Sicherung oder ein KI-Agent Daten ersetzt.');
  const button=(c,act,text,look='',face=text)=>`<button type="button"${look} data-act="${act}" data-v="${esc(c.name)}" aria-label="${text}: Kopie vom ${when(c)}">${face}</button>`;
  ul.innerHTML=shown.map(c=>`<li><span class="grow"><b>${when(c)}</b><small>${esc(c.occasion)}</small></span>${mayRestore()?button(c,'readcopy','Einspielen …'):''}${button(c,'delcopy','Löschen …',' class="del icon" title="Löschen …"',BIN)}</li>`).join('')+(shown.length<list.length?`<li><button type="button" class="quiet" data-act="allcopies">Alle ${list.length} Kopien anzeigen</button></li>`:'') }
function agentList({clients,privacy}){ const list=$('#agents'); if(!list)return; $('#privacy').textContent=privacy; $('#privacy').hidden=false;
  const button=(c,action,text,look='')=>`<button type="button"${look} data-act="agent" data-v="${c.client}" data-do="${action}" aria-label="${text}: ${esc(c.name)}">${text}</button>`;
  const buttons=c=>({not_found:button(c,'install','Eintrag anzeigen'),not_installed:button(c,'install','Einrichten …'),installed:button(c,'uninstall','Entfernen …',' class="del"'),differs:button(c,'install','Neu einrichten …')+button(c,'uninstall','Entfernen …',' class="del"')}[c.state]||'');
  list.innerHTML=clients.map(c=>`<li><span class="grow"><b>${esc(c.name)}</b><small>${esc(c.text)}</small></span>${buttons(c)}</li>`).join('')+'<li><span class="grow"><b>Claude Desktop</b><small>Wird dort eingerichtet: die „.mcpb“-Datei von der Projektseite in Claude Desktop öffnen.</small></span></li>' }
/* ---------- Über Mittagsband ---------- */
/* `back`: Rückkehr aus den Lizenzhinweisen, der Fokus steht dann wieder auf deren Schalter. */
function aboutDlg(info,back){ dialog({title:'Über Mittagsband',body:`<div class="about">${LOGO}<span><b>Mittagsband</b><small>Version ${esc(info.version)}</small></span></div>
  <p>Verteilt Schüler nach ihren Wünschen auf Kurse. Alle Daten bleiben auf diesem Rechner.</p>
  <ul class="years"><li><span class="grow"><b>Projektseite</b><small>${esc(info.page.replace('https://',''))}</small></span><button type="button" class="ext" data-act="project">Auf GitHub öffnen${EXTERN}</button></li>
  <li><span class="grow"><b>Lizenz</b><small>MIT, © 2026 DonKonfetti</small></span><button type="button" data-lic${back?' autofocus':''}>Lizenzhinweise</button></li></ul>`,
  init:()=>{ const b=$('#dlg [data-lic]'); b.onclick=()=>licensesDlg(b,()=>aboutDlg(info,true)).catch(failed) } }) }
/* Je Baustein ein Abschnitt. Sein Text entsteht erst beim Aufklappen; zusammen sind es rund 80.000 Zeilen. */
async function licensesDlg(from,back){ const parts=(await core('licenses')).split(/\r?\n={72}\r?\n(?=[^\n]+\nLizenzangabe: )/).slice(1).map(t=>t.trim().split(/\r?\n/)); if(!from.isConnected||!$('#dlg').open)return; // inzwischen geschlossen
  dialog({title:'Lizenzhinweise',wide:true,back,body:`<p>Mittagsband enthält ${parts.length} Bausteine anderer Autoren. Die Liste gilt für Windows, Linux und macOS gemeinsam. Klicken Sie auf einen Namen, um den Lizenztext zu lesen.</p>
  <div class="lic">${parts.map(([name,license],i)=>`<details data-i="${i}"><summary><b>${esc(name)}</b> <span class="mut">${esc(license.replace('Lizenzangabe: ',''))}</span></summary></details>`).join('')}</div>`,
  init:f=>{ for(const d of $$('.lic details',f))d.ontoggle=()=>{ if(!d.open||$('pre',d))return; const text=document.createElement('pre'); text.textContent=parts[d.dataset.i].slice(2).join('\n').trim(); d.append(text) } } }) }
const stamp=()=>{ const d=new Date(), n=x=>String(x).padStart(2,'0'); return [d.getFullYear(),n(d.getMonth()+1),n(d.getDate()),n(d.getHours())+n(d.getMinutes())+n(d.getSeconds())].join('-') };
/* Umfang nebeneinander, damit eine leere, alte oder falsche Sicherung auffällt. */
const compare=(backup,now)=>`<table class="cmp"><thead><tr><td></td>${now?'<th scope="col">Jetzt</th>':''}<th scope="col">Sicherung</th></tr></thead><tbody>${[['Schuljahre',c=>c.years.map(yl).join(', ')||'keine'],['Perioden',c=>c.periods],['Schüler',c=>c.students],['Kurse',c=>c.courses],['Wünsche',c=>c.wishes],['Verteilungen',c=>c.allocated]].map(([t,f])=>`<tr><th scope="row">${t}</th>${now?`<td>${f(now)}</td>`:''}<td>${f(backup)}</td></tr>`).join('')}</tbody></table>`;
/* Solange lässt sich nichts anderes bedienen. Escape beendet nur den Dateidialog, nicht die Sperre. */
let blocked=false, choosing=false; // `choosing`: Dateidialog offen oder Sicherung in Arbeit
async function block(text,job){ const d=$('#wait'); $('#wait-t').textContent=text; blocked=true; d.oncancel=e=>e.preventDefault(); d.onclose=()=>{ if(blocked&&!d.open)d.showModal() }; d.showModal(); try{ return await job() }finally{ blocked=false; d.close() } }
/* Der Dateidialog gehört dem Betriebssystem und sperrt dieses Fenster nicht überall. */
async function choose(command,args,text='Bitte wählen Sie die Datei im geöffneten Fenster aus.'){ if(blocked)return null; try{ return await block(text,async()=>{ await queue; choosing=true; try{ return await core(command,args) }finally{ choosing=false } }) }catch(e){ await failed(e); return null } }
async function newPeriod(x,year,mine){ if(!await save('save_period',{period:x},`${x.name} ${yl(year)} wurde angelegt.`,{},mine))return false;
  const p=S.periods.find(q=>q.start===x.start); if(p)Object.assign(U,{pid:p.id,step:1,q:'',fg:'',fh:'',wg:'',wh:'',ws:'',fail:null}); render(); return true }
function takeDlg(x,plan,mine){ const R=plan.rows.filter(r=>S.students[r.id]).sort((a,b)=>a.previous-b.previous||cmp(sname(a.id),sname(b.id))), same={};
  for(const r of R)(same[full(r.id).toLowerCase()]??=[]).push(r.id);
  const who=id=>{ const l=same[full(id).toLowerCase()]; return l.length>1?`<small class="mut">${esc(apart(l)(id))}</small>`:'' };
  dialog({wide:true,title:`Schüler für ${yl(plan.year)} übernehmen`,yes:'Übernehmen und anlegen',back:()=>periodDlg(null,x),body:`<p>Das Schuljahr ist neu. Mittagsband übernimmt die Schüler aus ${yl(plan.source)} und erhöht die Klasse. Passen Sie nur Ausnahmen an, etwa Wiederholer.</p><p class="mut" id="tk" role="status"></p><div class="tw take"><table><thead><tr><th>Übernehmen</th><th>Name</th><th>Bisher</th><th>Neue Klasse</th></tr></thead><tbody>${R.map((r,i)=>`<tr><td><input type="checkbox" name="k" value="${i}" aria-label="${esc(full(r.id))} übernehmen"${r.selected?' checked':''}></td><td>${esc(sname(r.id))}${who(r.id)}${r.leaves?' <span class="tag no">verlässt die Schule</span>':r.status==='active'?'':` <span class="tag">${STAT[r.status]}</span>`}</td><td>${r.previous}</td><td><select name="g${i}" aria-label="Neue Klasse für ${esc(full(r.id))}">${opts(GRADES,r.grade)}</select></td></tr>`).join('')}</tbody></table></div>`,
  init:f=>{ const u=()=>$('#tk').textContent=`${$$('[name=k]:checked',f).length} von ${R.length} Schülern ausgewählt.`; f.addEventListener('change',u); u() },
  save:d=>newPeriod({...x,students:d.getAll('k').map(i=>({id:R[i].id,grade:+d.get('g'+i)}))},plan.year,mine) }) }

/* ---------- Anzeige ---------- */
const P=()=>S.periods.find(p=>p.id===U.pid);
const years=k=>Object.keys(S.years).map(Number).filter(y=>S.years[y][k]).sort((a,b)=>b-a);
/* Unterscheidet gleichnamige Schüler; die Kennung erscheint nur, wenn sonst alles gleich ist. */
function apart(ids){ const facts=k=>{ const y=years(k)[0], r=S.years[y]?.[k]; return [r?`zuletzt ${yl(y)}, Klasse ${r.grade}`:'ohne Schuljahr',...(r?.group?[`Stammgruppe ${r.group}`]:[]),GEN[S.students[k].gender]||S.students[k].gender,...(r?.marks||[])].join(', ') }, seen={};
  for(const k of ids){ const t=facts(k); seen[t]=(seen[t]||0)+1 } return k=>{ const t=facts(k); return seen[t]>1?`${t}, Kennung ${k}`:t } }
const cname=o=>S.courses[o.course].name+(o.variant?` (${o.variant})`:''), sname=k=>S.students[k].last+', '+S.students[k].first, full=k=>S.students[k].first+' '+S.students[k].last;
const byName=l=>l.map(k=>[sname(k),k]).sort((a,b)=>cmp(a[0],b[0])).map(x=>x[1]);
/* Stammgruppen eines Schuljahres. Ohne Eintrag bleiben Spalte und Listenansicht dazu weg, der Filter ist gesperrt. */
const homes=y=>[...new Set(Object.values(S.years[y]).map(r=>r.group).filter(Boolean))].sort(cmp);
/* [Stammgruppe, Schüler …] in der Reihenfolge der Listen; Schüler ohne Stammgruppe stehen am Ende. */
function byHome(p,ks){ const m=new Map(); for(const k of ks){ const g=S.years[p.year][k]?.group||''; m.has(g)?m.get(g).push(k):m.set(g,[k]) } return [...m].sort(([a],[b])=>!a-!b||cmp(a,b)) }
const homeTitle=g=>g?`Stammgruppe ${g}`:'Ohne Stammgruppe';
/* Filter für Klasse und Stammgruppe: '' lässt alle durch, '-' nur Schüler ohne Stammgruppe, sonst '=' und ihr Name. */
const fits=(r,g,h)=>(!g||r.grade==g)&&(!h||r.group===h.slice(1));
const homeLeft=(h,hs)=>hs.length&&(h==='-'||hs.includes(h.slice(1)))?h:'';
const gradeSel=(id,v,w='')=>`<select id="${id}" aria-label="Klasse filtern"${w}>${opts({'':'Alle Klassen',...Object.fromEntries(Object.keys(GRADES).map(g=>[g,'Klasse '+g]))},v)}</select>`;
const homeSel=(id,v,hs,w='')=>`<select id="${id}" aria-label="Stammgruppe filtern"${w}${hs.length?'':' disabled'}>${opts(hs.length?{'':'Alle Stammgruppen',...Object.fromEntries(hs.map(g=>['='+g,g])),'-':'Ohne Stammgruppe'}:{'':'Keine Stammgruppen'},v)}</select>`;
const found=(k,q)=>!q||full(k).toLowerCase().includes(q)||sname(k).toLowerCase().includes(q);
const assigned=r=>Object.keys(r.assign).filter(k=>S.students[k]);
const hasW=(p,k)=>Object.values(p.wishes[k]||{}).some(w=>w.length);
const grades=a=>{ const r=[]; for(const x of [...a].sort((a,b)=>a-b)){const l=r.at(-1); l&&l[1]===x-1?l[1]=x:r.push([x,x])} return 'Klasse '+r.map(([a,b])=>a===b?a:a+'–'+b).join(', ') };
const cond=o=>[o.grades.length&&grades(o.grades),o.genders.map(g=>GEN[g]||g).join(' oder '),...o.marks,...o.other].filter(Boolean).join(' · ');
const capOf=(p,d)=>p.offers.filter(o=>o.day===d).reduce((n,o)=>n+(o.cap??Infinity),0);
function state(p){ const n=p.part.length,w=p.part.filter(k=>hasW(p,k)).length,short=p.days.filter(d=>capOf(p,d)<n),nc=new Set(p.offers.map(o=>o.course)).size,r=p.result;
  return {n,w,short,nc,ready:n>0&&nc>0&&!short.length,s:[0,[n?'ok':'',n?`${n} ${n===1?'nimmt':'nehmen'} teil`:'noch keine'],[nc?(short.length?'warn':'ok'):'',nc?(short.length?'zu wenig Plätze':pl(nc,'Kurs','Kurse')):'noch keine'],[w&&w===n?'ok':'',`${w} von ${n}`],[r?(r.stale?'warn':'ok'):'',r?(r.stale?'erneut nötig':'erledigt'):'offen'],[r?(r.stale?'warn':'ok'):'',r?(r.stale?'veraltet':'fertig'):'noch nicht da']]} }

function steps(st){ return [1,2,3,4,5].map(i=>`<button data-act="step" data-v="${i}"${U.step===i?' aria-current="step"':''}><span class="dot ${st.s[i][0]}" aria-hidden="true">${st.s[i][0]==='ok'?TICK:st.s[i][0]==='warn'?'!':i}</span><span><b>${STEP[i]}</b><small>${st.s[i][1]}</small></span></button>`).join('') }
/* Ohne geöffnete Planung oder ohne Periode gibt es keine Planungsschritte. */
function start(){ const page=(title,text,button='')=>`<div class="empty"><h2>${title}</h2>${text}${button}</div>`, path=`<p class="path">${esc(START.file||'')}</p>`; nav();
  $('#main').innerHTML=S?page('Noch keine Periode',`<p>Eine Periode ist ein Zeitraum, für den Sie Schüler auf Kurse verteilen, zum Beispiel ein Halbjahr.</p>`,'<button class="main" data-act="newp">Erste Periode anlegen</button>')
  :START.error?page('Die Planung lässt sich nicht öffnen',`<p role="alert">${esc({internal:'Die Datei ist beschädigt.',schema_incompatible:'Die Datei stammt aus einer anderen Version von Mittagsband oder ist beschädigt.'}[START.error.code]||START.error.message)}</p>${path}${START.damaged?'<p>Haben Sie eine Sicherung, können Sie damit weiterarbeiten. Diese Datei bleibt dabei erhalten.</p>':''}`,'<button class="main" data-act="again">Erneut versuchen</button>'+(START.damaged?' <button data-act="restore">Sicherung einspielen …</button>':''))
  :page('Willkommen bei Mittagsband',`<p>Hier gibt es noch keine Planung. Mittagsband legt eine leere an und speichert sie auf diesem Rechner:</p>${path}`,'<button class="main" data-act="create">Neue Planung beginnen</button> <button data-act="restore">Sicherung einspielen …</button>');
  $('#main button').focus() }
/* Aufgeklappte Schuljahre. Das einer neu geöffneten Periode klappt auf, danach gilt die Wahl des Benutzers, bis das Programm endet. */
const unfolded=new Set(); let unfoldedFor='';
const stale=q=>!!q.result?.stale;
/* Schuljahre ohne Periode bleiben sichtbar, damit sich ihre Schülerdaten löschen lassen. */
function nav(){ const years=S?Object.keys(S.years).map(Number).sort((a,b)=>b-a):[], p=S&&P();
  const opened=p?`${p.year} ${p.id}`:''; if(opened!==unfoldedFor){ unfoldedFor=opened; if(p)unfolded.add(p.year) } // Nach einem Datenwechsel kann dieselbe Kennung eine andere Periode meinen.
  $('#nav').innerHTML=`<div class="brand">${LOGO}Mittagsband</div>`+(S&&S.periods.length?'<button class="new" data-act="newp">+ Neue Periode</button>':'')+years.map(y=>navYear(y,years.length>1)).join('')+`<div class="low">${years.length?'<button data-act="years">Schuljahre verwalten</button>':''}<button data-act="settings">Einstellungen</button><button data-act="about">Über Mittagsband</button></div>` }
/* Ein einzelnes oder leeres Schuljahr lässt sich nicht einklappen. Eingeklappt nennt es veraltete Verteilungen statt der Zahl der Perioden.
   Ohne das feste Leerzeichen läsen Vorlesehilfen „Schuljahr2026/27“. */
function navYear(y,several){ const l=newest().filter(q=>q.year===y), folds=several&&l.length>0, open=!folds||unfolded.has(y), old=l.filter(stale).length;
  const name=`<b><span class="say">Schuljahr&nbsp;</span>${yl(y)}</b>`, note=!l.length?'<small>Keine Periode</small>':open?'':old?`<small class="stale">${old} veraltet</small>`:`<small>${pl(l.length,'Periode','Perioden')}</small>`;
  return `<h3>${folds?`<button data-act="fold" data-v="${y}" aria-expanded="${open}"${!open&&P()?.year===y?' aria-current="true"':''}>${CHEVRON}${name}${note}</button>`:`<span>${name}${note}</span>`}</h3>`
    +(open&&l.length?`<div class="periods">${l.map(q=>`<button data-act="open" data-v="${esc(q.id)}"${q.id===U.pid?' aria-current="page"':''}>${esc(q.name)}<small${stale(q)?' class="stale"':''}>${q.result?(stale(q)?'Verteilung veraltet':'Verteilt'):'In Vorbereitung'}</small></button>`).join('')}</div>`:'') }
function render(){ $('#say').textContent=''; if(S&&!P())Object.assign(U,{pid:newest()[0]?.id??'',wg:'',wh:'',ws:'',step:1,fail:null}); if(!S||!P())return start();
  const p=P(), st=state(p), hs=homes(p.year); nav();
  /* Beide Filter in jedem Schritt prüfen: Sonst griffe eine entfallene Stammgruppe wieder, sobald sie neu eingetragen wird. */
  U.fh=homeLeft(U.fh,hs); U.wh=homeLeft(U.wh,hs);
  const old=$('#body'), top=old?.dataset.k===U.pid+U.step?old.scrollTop:0, wtop=$('.wl ul')?.scrollTop;
  $('#main').innerHTML=`<div class="top"><div class="row"><h1>${esc(p.name)} ${yl(p.year)}</h1><span class="mut">${de(p.start)} bis ${de(p.end)}</span><button class="quiet" data-act="editp" aria-label="Periode bearbeiten">Bearbeiten</button></div><div class="steps">${steps(st)}</div></div>
  <div id="body" data-k="${esc(U.pid+U.step)}">${[0,vStudents,vCourses,vWishes,vRun,vLists][U.step](p,st)}</div>${U.step<4?`<div class="foot"><button${U.step===3?'':' class="main"'} data-act="step" data-v="${U.step+1}">Weiter zu ${STEP[U.step+1]}</button></div>`:''}`;
  $('#body').scrollTop=top; if(U.step===1&&$('#rows'))rows(); if(U.step===3&&$('#wul')){ wlist(); if(wtop!=null)$('.wl ul').scrollTop=wtop; options() } }
const note=(k,t,b='')=>`<div class="note ${k}"><span class="grow">${t}</span>${b}</div>`;

function vStudents(p){ if(!Object.keys(S.years[p.year]).length)return`<div class="empty"><h2>Noch keine Schüler</h2><p>Nehmen Sie die Schüler des Schuljahres ${yl(p.year)} auf. Danach geht es mit den Kursen weiter.</p><button class="main" data-act="news">Ersten Schüler aufnehmen</button></div>`;
  const hs=homes(p.year);
  return`<div class="head"><input id="q" type="search" placeholder="Name suchen" aria-label="Name suchen" style="width:240px" value="${esc(U.q)}">${gradeSel('fg',U.fg,' style="width:150px"')}${homeSel('fh',U.fh,hs,' style="width:200px"')}<span class="mut" id="cnt" role="status"></span><button class="main" style="margin-left:auto" data-act="news">+ Schüler aufnehmen</button></div>
  <div class="tw"><table><thead><tr><th style="width:96px">Nimmt teil</th><th>Name</th><th>Klasse</th>${hs.length?'<th>Stammgruppe</th>':''}<th>Geschlecht</th><th>Merkmale</th></tr></thead><tbody id="rows"></tbody></table></div>` }
function rows(){ const p=P(),R=S.years[p.year],q=U.q.trim().toLowerCase(),all=Object.keys(R),part=new Set(p.part),l=byName(all.filter(k=>found(k,q)&&fits(R[k],U.fg,U.fh))), home=homes(p.year).length>0;
  $('#cnt').textContent=l.length===all.length?`${all.length} Schüler`:`${l.length} von ${all.length} Schülern`;
  $('#rows').innerHTML=l.map(k=>{const on=part.has(k);return`<tr data-act="stud" data-v="${esc(k)}" class="${on?'':'off'}"><td><input type="checkbox" data-part="${esc(k)}" aria-label="${esc(full(k))} nimmt teil"${on?' checked':''}></td><td><button class="name" data-act="stud" data-v="${esc(k)}">${esc(sname(k))}</button>${R[k].status==='active'?'':` <span class="tag no">${STAT[R[k].status]}</span>`}</td><td>${R[k].grade}</td>${home?`<td>${esc(R[k].group)}</td>`:''}<td>${esc(GEN[S.students[k].gender]||S.students[k].gender)}</td><td>${R[k].marks.map(m=>`<span class="tag">${esc(m)}</span>`).join('')}</td></tr>`}).join('')||'<tr><td colspan="6" class="mut">Kein Schüler passt zur Suche.</td></tr>' }

function vCourses(p,st){ const cs=[...new Set(p.offers.map(o=>o.course))].sort((a,b)=>cmp(S.courses[a].name,S.courses[b].name));
  if(!cs.length)return`<div class="empty"><h2>Noch keine Kurse</h2><p>Legen Sie fest, welche Kurse an ${p.days.map(d=>DAY[d]).join(', ')} stattfinden.</p><button class="main" data-act="newc">Ersten Kurs anlegen</button></div>`;
  const cell=(c,d)=>{ const l=p.offers.filter(o=>o.course===c&&o.day===d), name=esc(S.courses[c].name); return l.map(o=>`<button data-act="offer" data-v="${esc(c)}" data-d="${d}" data-o="${esc(o.id)}" aria-label="${esc(cname(o))} am ${DAY[d]} ändern">${o.variant?esc(o.variant)+': ':''}${o.cap==null?'Unbegrenzt':pl(o.cap,'Platz','Plätze')}<small>${esc(cond(o))||'für alle'}</small></button>`).join('')||`<button class="add" data-act="offer" data-v="${esc(c)}" data-d="${d}" aria-label="${name} am ${DAY[d]} anbieten">+</button>` };
  return`<div class="head"><p class="grow">Klicken Sie auf einen Tag, um Plätze und Bedingungen zu ändern.</p><button class="main" data-act="newc">+ Neuer Kurs</button></div>
  <div class="tw"><table class="matrix"><thead><tr><th>Kurs</th>${p.days.map(d=>`<th>${DAY[d]}</th>`).join('')}</tr></thead><tbody>${cs.map(c=>`<tr><td><button class="name" data-act="course" data-v="${esc(c)}"><b>${esc(S.courses[c].name)}</b><small>${esc(S.courses[c].lead)||'ohne Leitung'}</small></button></td>${p.days.map(d=>`<td>${cell(c,d)}</td>`).join('')}</tr>`).join('')}</tbody>
  <tfoot><tr><td><b>Plätze gesamt</b><br><span class="mut">für ${st.n} Schüler</span></td>${p.days.map(d=>{const c=capOf(p,d),bad=c<st.n;return`<td><b style="color:var(--${bad?'bad':'ok'})">${c===Infinity?'unbegrenzt':c}</b><br><span class="mut">${bad?`${st.n-c} zu wenig`:'reicht aus'}</span></td>`}).join('')}</tr></tfoot></table></div>` }

/* ---------- Wünsche ---------- */
/* Alle Teilnehmer, die zu Klasse und Stammgruppe passen; Suche und „Nur ohne Wünsche“ schränken nur die Liste weiter ein. */
const wgroup=p=>p.part.filter(k=>fits(S.years[p.year][k],U.wg,U.wh));
const wl=p=>{ const q=U.wq.trim().toLowerCase(); return byName(wgroup(p).filter(k=>found(k,q)&&(!U.open||!hasW(p,k)||k===U.ws))) };
const wopen=p=>wgroup(p).filter(k=>!hasW(p,k)).length;
/* Der gezeigte Schüler gehört zur Auswahl, damit niemand Wünsche beim falschen einträgt. Passt keiner, bleibt er stehen. */
function wpick(p){ const g=wgroup(p), l=byName(g.length?g:p.part); if(!l.includes(U.ws)&&(g.length||!p.part.includes(U.ws)))U.ws=l.find(k=>!hasW(p,k))||l[0] }
function vWishes(p,st){ if(!st.n||!st.nc)return`<div class="empty"><h2>Hier fehlt noch etwas</h2><p>Wünsche können Sie eintragen, sobald es Schüler und Kurse gibt.</p><button class="main" data-act="step" data-v="${st.n?2:1}">Zu ${STEP[st.n?2:1]}</button></div>`;
  const hs=homes(p.year); wpick(p);
  return`<div class="wish"><div class="wl"><input id="wq" type="search" placeholder="Name suchen" aria-label="Schüler suchen" value="${esc(U.wq)}">${gradeSel('wg',U.wg)}${homeSel('wh',U.wh,hs)}<label class="ck" style="margin-top:10px"><input type="checkbox" id="wo"${U.open?' checked':''}><span>Nur ohne Wünsche (<span id="wn">${wopen(p)}</span>)</span></label><ul id="wul"></ul></div>
  <div class="wf">${wcard(p)}</div></div>` }
function wcard(p){ const k=U.ws,r=S.years[p.year][k];
  return`<div class="card"><div class="row"><h2>${esc(full(k))}</h2><span class="mut">${esc(['Klasse '+r.grade,r.group,r.marks.join(', ')].filter(Boolean).join(' · '))}</span></div><p class="mut" style="margin:4px 0 16px">Tippen Sie die ersten Buchstaben und drücken Sie Enter. Jede Auswahl wird sofort gespeichert.</p>
  ${p.days.map(d=>`<div class="day"><b>${DAY[d]}</b>${Array.from({length:p.max},(_,i)=>{const w=p.wishes[k]?.[d]||[],o=w[i]&&p.offers.find(o=>o.id===w[i]);return`<div class="f"><span aria-hidden="true">${i+1}. Wunsch</span><div class="cb"><input id="w${d}-${i}" data-cb="${d}" data-i="${i}" role="combobox" aria-autocomplete="list" aria-expanded="false" aria-controls="cbl" aria-label="${DAY[d]} ${i+1}. Wunsch" autocomplete="off" value="${o?esc(cname(o)):''}" placeholder="${i>w.length?'erst den '+i+'. Wunsch':'Kurs wählen'}"${i>w.length?' disabled':''}>${o?`<button class="x" tabindex="-1" data-act="wx" data-d="${d}" data-i="${i}" aria-label="${i+1}. Wunsch am ${DAY[d]} entfernen">×</button>`:''}</div></div>`}).join('')}</div>`).join('')}
  <div class="row" style="border-top:1px solid var(--line);padding-top:16px"><button data-act="wprev">Voriger</button><span class="grow"></span><button class="main" id="wnext" data-act="wnext">Nächster Schüler</button></div></div>` }
function wlist(){ const p=P(); $('#wul').innerHTML=wl(p).map(k=>`<li><button data-act="ws" data-v="${esc(k)}"${k===U.ws?' aria-current="true"':''}><i>${hasW(p,k)?TICK:''}</i>${esc(sname(k))}</button></li>`).join('')||'<li class="mut" style="padding:8px">Niemand gefunden.</li>' }
/* Wechselt der gezeigte Schüler ohne den Fokus, sagt das nur diese unsichtbare Statusmeldung an. `render` leert sie. */
const sayStudent=before=>{ if(before&&before!==U.ws)$('#say').textContent=`Angezeigt wird ${full(U.ws)}` };
/* Die Auswahllisten bleiben dabei stehen: Neu gezeichnet verlören sie beim Tippen die bisherigen Buchstaben. */
function wfilter(){ cbClose(); const p=P(),k=U.ws; wpick(p); $('#wn').textContent=wopen(p); wlist(); if(k!==U.ws){ const f=$('.wf'); f.innerHTML=wcard(p); f.scrollTop=0; sayStudent(k); options() } $('.wl [aria-current]')?.scrollIntoView({block:'nearest'}) }

/* Zulässige Kurse je Tag kommen einmal je Schüler vom Kern, nicht bei jedem Tastendruck. */
let OPT={key:'',days:null};
async function options(){ const key=U.pid+' '+U.ws; if(OPT.key===key)return; const mine=OPT={key,days:null}; // Nach einem Neuladen zählt nur die neue Anfrage.
  try{ const days=await core('wish_options',{period:U.pid,student:U.ws}); if(OPT!==mine)return; OPT.days=Object.fromEntries(Object.entries(days).map(([d,l])=>[d,new Set(l.filter(x=>x.eligible).map(x=>x.offer))])); if(CB)cbOpen(CB.inp,CB.all) }
  catch(e){ if(OPT!==mine)return trouble(e); OPT={key:'',days:null}; if(e.code!=='conflict')failed(e) } }

let CB=null;
function cbOpen(inp,all=false){ const p=P(),d=+inp.dataset.cb,i=+inp.dataset.i,w=p.wishes[U.ws]?.[d]||[],q=all?'':inp.value.trim().toLowerCase(),ok=OPT.days?.[d];
  const l=!ok?[]:p.offers.filter(o=>{const n=cname(o).toLowerCase();return o.day===d&&(n.startsWith(q)||n.split(/[\s-]+/).some(x=>x.startsWith(q)))}).map(o=>({o,no:w.includes(o.id)&&w[i]!==o.id?`schon ${w.indexOf(o.id)+1}. Wunsch`:ok.has(o.id)?'':'nur '+cond(o)})).sort((a,b)=>!!a.no-!!b.no||cmp(cname(a.o),cname(b.o)));
  $('.cb ul')?.remove(); const u=document.createElement('ul'), on=l.findIndex(x=>!x.no); u.id='cbl'; u.setAttribute('role','listbox'); u.setAttribute('aria-label','Kurse');
  u.innerHTML=l.map((x,n)=>`<li role="option" id="cbo${n}" data-o="${esc(x.o.id)}" aria-selected="${n===on}" class="${n===on?'on':''}"${x.no?' aria-disabled="true"':''}>${esc(cname(x.o))}${x.no?`<small>${esc(x.no)}</small>`:''}</li>`).join('')||`<li aria-disabled="true">${ok?'Kein Kurs gefunden':'Kurse werden geladen …'}</li>`;
  inp.after(u); inp.setAttribute('aria-expanded','true'); on<0?inp.removeAttribute('aria-activedescendant'):inp.setAttribute('aria-activedescendant','cbo'+on); CB={inp,d,i,all};
  u.onmousedown=e=>{ e.preventDefault(); const li=e.target.closest('li[data-o]'); if(li&&!li.hasAttribute('aria-disabled'))cbPick(li.dataset.o) } }
function cbClose(){ if(!CB)return; const {inp,d,i}=CB; CB=null; $('.cb ul')?.remove(); if(!inp.isConnected)return; inp.setAttribute('aria-expanded','false'); inp.removeAttribute('aria-activedescendant'); const o=P().offers.find(o=>o.id===P().wishes[U.ws]?.[d]?.[i]); inp.value=o?cname(o):''; caughtUp() }
function cbPick(o){ const {d,i}=CB; CB=null; const w=[...(P().wishes[U.ws]?.[d]||[])]; w[i]=o; setWishes(d,w); const f=$$('.wf input'); (f.slice(f.findIndex(x=>x.id===`w${d}-${i}`)+1).find(x=>!x.disabled)||$('#wnext')).focus() }
/* Sofort anzeigen und der Reihe nach speichern, damit schnelles Tippen nicht auf den Kern wartet. */
const lost=new Set(); let why='';
function setWishes(day,offers){ const p=P(),k=U.ws,name=full(k),mine=epoch; (p.wishes[k]??={})[day]=offers; if(p.result)p.result.stale=true; render(); waiting++;
  serial(async()=>{ try{ if(outdated(mine))throw null; const r=await core('set_wishes',{period:p.id,student:k,weekday:day,offers}); if(waiting===1)S=r.saved }
    catch(e){ undone++; lost.add(name); if(e){ trouble(e); why=e.code==='conflict'?'Die Daten wurden an anderer Stelle geändert.':e.message||String(e); await resync() } } finally{ waiting-- }
    if(!waiting&&lost.size){ const text=`${why} Bitte prüfen Sie die Wünsche von ${[...lost].join(', ')} und tragen Sie Fehlendes neu ein.`; lost.clear(); why=''; await box('Wünsche nicht vollständig gespeichert',text.trim(),'') } }) }
/* Ruft das Programm beim Schließen des Fensters auf. Geht beim Speichern etwas schief, bleibt es offen. */
function stillBusy(){ if(blocked)$('#wait-t').textContent='Mittagsband wartet noch auf den Datenträger. Antwortet er nicht, können Sie das Fenster nach einer Minute schließen. Prüfen Sie danach, ob die Sicherung vollständig ist.' }
async function closing(){ invoke('closing_heard').catch(trouble); if(choosing){ await themes; return core('close',{ready:true}) } const before=undone; leaving=true; halt();
  /* Bis alles gespeichert ist, lässt sich weiterarbeiten: auch darauf warten, ebenso auf ein abgeschicktes Formular, das vor dem Speichern noch nachfragt. Danach nimmt das Fenster nichts mehr an. */
  for(let last={};jobs||unsaved||last!==sent;){ last=sent; await Promise.allSettled([queue,sent,themes]) }
  const ready=before===undone; document.body.inert=ready; try{ await invoke('close',{ready}) }finally{ document.body.inert=false; leaving=false; caughtUp() } }
function wmove(s){ const p=P(),g=wgroup(p),l=U.open?byName(g.filter(k=>k===U.ws||!hasW(p,k))):wl(p),i=l.indexOf(U.ws); if(!l.some(k=>k!==U.ws))return toast(U.open&&g.length&&!wopen(p)?`Alle Schüler${U.wg||U.wh?' dieser Auswahl':''} haben Wünsche.`:'Kein weiterer Schüler in der Liste.');
  U.ws=i<0?l.at(s<0?-1:0):l[(i+s+l.length)%l.length]; render(); $('.wl [aria-current]')?.scrollIntoView({block:'nearest'}); $('.wf input')?.focus() }

/* ---------- Verteilen und Listen ---------- */
function vRun(p,st){ const li=(k,t,x,b='')=>`<li><span class="dot ${k}" aria-hidden="true">${k==='ok'?TICK:k==='info'?'i':'!'}</span><div class="grow"><b>${t}</b><p>${x}</p></div>${b}</li>`, go=(i,t)=>`<button data-act="step" data-v="${i}">${t}</button>`, r=p.result, ready=st.ready;
  if(U.busy){ return`<div class="check" role="status"><h2>Die beste Verteilung wird gesucht …</h2><p class="mut" style="margin:6px 0 20px">Das kann etwas dauern.</p><progress aria-label="Verteilung läuft"></progress><p style="margin-top:20px"><button data-act="stop">Abbrechen</button></p></div>` }
  return`<div class="check"><h2>${r&&!r.stale?'Die Schüler sind verteilt':'Ist alles bereit?'}</h2>${U.fail?`<div style="margin-top:14px">${note('bad',esc(U.fail)+' Erhöhen Sie die Plätze oder lockern Sie eine Bedingung.')}</div>`:''}<ul>
  ${st.n?li('ok',`${st.n} Schüler ${st.n===1?'nimmt':'nehmen'} teil`,'Jeder bekommt an jedem Kurstag genau einen Platz.'):li('warn','Noch keine Schüler','Mindestens ein Schüler muss teilnehmen.',go(1,'Zu Schüler'))}
  ${!st.nc?li('warn','Noch keine Kurse','Legen Sie zuerst Kurse an.',go(2,'Zu Kurse')):st.short.length?li('warn','Zu wenig Plätze',`Am ${st.short.map(d=>DAY[d]).join(' und ')} gibt es weniger Plätze als Schüler.`,go(2,'Kurse ansehen')):li('ok','Genug Plätze an jedem Tag',`${pl(st.nc,'Kurs','Kurse')} an ${p.days.map(d=>DAY[d]).join(', ')}.`)}
  ${st.w===st.n&&st.n?li('ok','Alle haben Wünsche abgegeben','Mittagsband erfüllt so viele wie möglich.'):st.w?li('info',`${st.n-st.w} Schüler ohne Wünsche`,'Auch sie werden verteilt und bekommen passende freie Plätze.',go(3,'Wünsche eintragen')):st.n?li('warn','Noch keine Wünsche eingetragen','Sie können trotzdem verteilen. Dann bekommen alle Schüler passende freie Plätze.',go(3,'Wünsche eintragen')):''}
  </ul>
  <div class="row"><button class="main go" data-act="run"${ready?'':' disabled'}>${r?'Neu verteilen':'Jetzt verteilen'}</button>${r&&!r.stale?'<button data-act="step" data-v="5" style="min-height:48px">Listen ansehen</button>':''}${ready?'':'<span class="mut">Beheben Sie zuerst die offenen Punkte.</span>'}</div></div>` }

function vLists(p){ const r=p.result; if(!r)return`<div class="empty"><h2>Noch keine Listen</h2><p>Die Kurs- und Schülerlisten entstehen beim Verteilen.</p><button class="main" data-act="step" data-v="4">Zu Verteilen</button></div>`;
  let first=0,more=0,none=0,free=0; const wished=(k,d)=>(p.wishes[k]?.[d]||[]).length;
  for(const k in r.assign)for(const d in r.assign[k]){ const w=r.assign[k][d][1]; w===1?first++:w?more++:wished(k,d)?none++:free++ }
  const ks=byName(assigned(r)); if(!p.days.includes(U.ld))U.ld=p.days[0];
  const home=homes(p.year).length>0; if(U.lt==='g'&&!home)U.lt='k';
  const tag=(k,d)=>{ if(r.stale)return''; const w=r.assign[k][d][1]; return w?`<span class="tag ${w===1?'w1':''}">${w}. Wunsch</span>`:wished(k,d)?'<span class="tag no">nicht gewünscht</span>':'' };
  const grade=k=>S.years[p.year][k]?.grade??'';
  const table=ks=>`<table class="lt"><thead><tr><th>Name</th><th>Klasse</th>${p.days.map(d=>`<th>${DAY[d]}</th>`).join('')}</tr></thead><tbody>${ks.map(k=>`<tr><td>${fit(sname(k),55,9.5)}</td><td>${grade(k)}</td>${p.days.map(d=>{const a=r.assign[k][d],o=a&&p.offers.find(o=>o.id===a[0]);return`<td>${o?esc(cname(o))+' '+tag(k,d):'<span class="mut">fehlt</span>'}</td>`}).join('')}</tr>`).join('')}</tbody></table>`;
  return`${r.stale?`<div class="np">${note('warn','<b>Diese Listen sind veraltet.</b> Seit der Verteilung wurde etwas geändert.','<button data-act="step" data-v="4">Neu verteilen</button>')}</div>`:`<div class="kpi np"><div><b>${first}</b>Plätze nach 1. Wunsch</div>${p.max>1?`<div><b>${more}</b>nach weiterem Wunsch</div>`:''}<div><b>${none}</b>Wunsch nicht erfüllt</div>${free?`<div><b>${free}</b>ohne Wunschangabe</div>`:''}</div>`}
  ${!r.stale&&!r.optimal&&!START.examples?`<div class="np">${note('warn',`<b>Vielleicht geht es noch besser.</b> ${r.timed_out?'Die Rechenzeit war zu Ende, bevor die beste Verteilung feststand.':'Es ist nicht nachgewiesen, dass dies die beste Verteilung ist.'} Alle Plätze sind gültig vergeben.`)}</div>`:''}
  <div class="head"><div class="seg"><button data-act="lt" data-v="k" aria-pressed="${U.lt==='k'}">Nach Kurs</button><button data-act="lt" data-v="s" aria-pressed="${U.lt==='s'}">Nach Schüler</button>${home?`<button data-act="lt" data-v="g" aria-pressed="${U.lt==='g'}">Nach Stammgruppe</button>`:''}</div>${U.lt==='k'?`<div class="seg">${p.days.map(d=>`<button data-act="ld" data-v="${d}" aria-pressed="${U.ld===d}">${DAY[d]}</button>`).join('')}</div>`:''}<span class="grow"></span><button data-act="print">Drucken</button></div>
  ${U.lt==='k'?`<h2 style="margin-bottom:12px">${DAY[U.ld]}</h2><div class="lists">${p.offers.filter(o=>o.day===U.ld).sort((a,b)=>cmp(cname(a),cname(b))).map(o=>{const l=ks.filter(k=>r.assign[k][U.ld]?.[0]===o.id);return`<section><h3>${esc(cname(o))}<span class="mut">${l.length}${o.cap==null?'':' von '+o.cap}</span></h3>${l.map(k=>`<div><span>${esc(sname(k))}</span><span class="mut">Kl. ${grade(k)}</span></div>`).join('')||'<p class="mut">Niemand zugeteilt</p>'}</section>`}).join('')}</div>`
  :U.lt==='g'?byHome(p,ks).map(([g,l])=>`<section class="home"><h2>${esc(homeTitle(g))} <span class="mut">${pl(l.length,'Schüler','Schüler')}</span></h2>${table(l)}</section>`).join(''):table(ks)}` }

/* Druckseiten selbst zusammenstellen: Seitenumbruch, Kopfwiederholung und Spalten
   verhalten sich in WebKit und WebView2 zu unterschiedlich. ROWS passt auf A4. */
const ROWS=40;
/* Lange Namen zweizeilig in kleinerer Schrift statt abgeschnitten; die Zeilenhöhe bleibt gleich.
   mm knapp angesetzt: WebKitGTK druckt rund 16 % größer als angegeben. */
const pen=document.createElement('canvas').getContext('2d');
const fit=(text,mm,pt,bold='')=>{ pen.font=`${bold} 100px ${getComputedStyle(document.body).fontFamily}`; return pen.measureText(text).width/100*pt*.3528>mm?`<span class="long">${esc(text)}</span>`:esc(text) };
function printPages(){ const p=P(),r=p.result,ks=byName(assigned(r)),grade=k=>S.years[p.year][k]?.grade??'',pages=[];
  /* [Überschrift, Inhalt, Seite, Seiten]: Jede Stammgruppe zählt ihre Seiten selbst, damit sich ihre Liste einzeln weitergeben lässt. */
  const when=`${p.name} ${yl(p.year)}`, sheets=(title,ks)=>{ const n=Math.ceil(ks.length/(ROWS-1)); for(let i=0;i<n;i++)pages.push([title,`<table><tr><th>Name</th><th>Klasse</th>${p.days.map(d=>`<th>${DAY[d]}</th>`).join('')}</tr>${ks.slice(i*(ROWS-1),(i+1)*(ROWS-1)).map(k=>`<tr><td>${esc(sname(k))}</td><td>${grade(k)}</td>${p.days.map(d=>{const o=p.offers.find(o=>o.id===r.assign[k][d]?.[0]);return`<td>${o?fit(cname(o),96/p.days.length-1,9.5):'fehlt'}</td>`}).join('')}</tr>`).join('')}</table>`,i+1,n]) };
  if(U.lt==='s')sheets(`${when} · Kurse nach Schüler`,ks);
  else if(U.lt==='g')for(const [g,l] of byHome(p,ks))sheets(`${homeTitle(g)} · ${when}`,l);
  else { const columns=[]; let c=[]; const flush=()=>{ if(c.length){columns.push(c);c=[]} };
    for(const o of p.offers.filter(o=>o.day===U.ld).sort((a,b)=>cmp(cname(a),cname(b)))){ const l=ks.filter(k=>r.assign[k][U.ld]?.[0]===o.id);
      if(c.length&&c.length+Math.min(l.length,5)+3>ROWS)flush(); if(c.length)c.push('<tr><td colspan="2"></td></tr>');
      c.push(`<tr><th>${fit(cname(o),41,9,'bold')}</th><th>${l.length}</th></tr>`); if(!l.length)c.push('<tr><td colspan="2">Niemand zugeteilt</td></tr>');
      for(const k of l){ if(c.length===ROWS){ flush(); c.push(`<tr><th colspan="2">${esc(cname(o))} (Fortsetzung)</th></tr>`) } c.push(`<tr><td>${fit(sname(k),41,9)}</td><td>Kl. ${grade(k)}</td></tr>`) } }
    flush(); const n=Math.ceil(columns.length/3); for(let i=0;i<columns.length;i+=3)pages.push([`${when} · ${DAY[U.ld]}`,columns.slice(i,i+3).map(c=>`<table class="col"><colgroup><col><col class="grade"></colgroup>${c.join('')}</table>`).join(''),i/3+1,n]) }
  return pages.map(([title,body,i,n])=>`<section><h1>${fit(title,150,15,'bold')}</h1>${body}<p>${r.stale?'Veralteter Stand. ':''}Seite ${i} von ${n}</p></section>`).join('') }

/* ---------- Bedienung ---------- */
/* Laufendes im Kern abbrechen; wiederholen, falls er den Auftrag gerade erst annimmt. */
function halt(){ U.stop=true; const again=()=>{ if(U.busy&&U.stop){ invoke('cancel'); setTimeout(again,100) } }; again() }
const busy=()=>U.busy&&(toast(`Bitte warten Sie, bis die Verteilung fertig ist.`),true);
/* Der Kern kennt den neuen Stand womöglich schon; eine Zustimmung zum gezeigten gälte dann für einen anderen. */
const reloading=()=>loading>0&&(toast('Die Planung wird gerade neu geladen. Bitte versuchen Sie es noch einmal.'),true);
let deleting=false, opening=false, preparing=false; // gegen doppelte Klicks. `preparing` sperrt nur die KI-Agenten, weil `plan_agent` dauern kann.
const A={
  async again(b){ b.disabled=true; await boot() },
  create(b){ b.disabled=true; return serial(async()=>{ try{ await core('create') }catch(e){ await failed(e) } await boot() }) },
  open(b){ if(busy())return; const p=S.periods.find(p=>p.id===b.dataset.v); Object.assign(U,{pid:p.id,step:p.result&&!p.result.stale?5:1,q:'',fg:'',fh:'',wg:'',wh:'',ws:'',fail:null}); redraw(); refresh() },
  fold(b){ const y=+b.dataset.v, focus=keepFocus(); unfolded.delete(y)||unfolded.add(y); nav(); focus() },
  step(b){ if(busy())return; U.step=+b.dataset.v; redraw(); if(U.step===3)$$('.wf input').find(i=>!i.disabled&&!i.value)?.focus({preventScroll:true}); refresh() },
  newp(){ if(!busy())periodDlg() }, editp(){ if(!busy())periodDlg(P()) }, newc(){courseDlg()}, course(b){courseDlg(b.dataset.v)}, offer(b){offerDlg(b.dataset.v,+b.dataset.d,b.dataset.o)},
  years(){ if(!busy())yearsDlg() },
  async about(){ if(busy())return; try{ const info=await core('about'); if(U.busy||$('dialog[open]'))return; aboutDlg(info); $('#dlg').addEventListener('close',()=>$('[data-act=about]')?.focus(),{once:true}) }catch(e){ await failed(e) } },
  settings(){ if(!busy())settingsDlg() }, area(b){ showArea(b.dataset.v) },
  relist(b){ return loadList(b.dataset.v) },
  /* Erst zeigen, was ausgeführt wird, dann fragen. In der Warteschlange, damit das Fenster beim Schließen darauf wartet.
     Wer inzwischen den Bereich verlassen hat, wird nicht mehr gefragt: Dort kann schon ein Dateidialog offen sein. */
  async agent(b){ if(preparing)return; preparing=true; const client=b.dataset.v, install=b.dataset.do==='install', ul=$('#agents'), visit=areaVisit, closed=()=>!b.isConnected||!$('#dlg').open||visit!==areaVisit; let asked=false; try{ const p=await core('plan_agent',{client,action:b.dataset.do}); if(closed())return; asked=true; const privacy=install?`<div class="note warn">${esc($('#privacy').textContent)}</div>`:'';
      if(p.manual)return await box(`${p.name}: Eintrag von Hand`,{html:`${privacy}<p>Mittagsband findet das Programm nicht. Ist es trotzdem installiert, können Sie diesen Eintrag markieren, kopieren und selbst einfügen in:</p><p class="path">${esc(p.manual.file)}</p><pre class="path">${esc(p.manual.text)}</pre>`},'');
      if(p.commands.length&&!await box(install?`${p.name} einrichten?`:`Aus ${p.name} entfernen?`,{html:`${privacy}${p.notes.map(n=>`<p>${esc(n)}</p>`).join('')}<p>Mittagsband führt aus:</p><pre class="path">${esc(p.commands.join('\n'))}</pre>`},install?'Einrichten':'Entfernen',install?'main':'bad'))return;
      changedList('agents',ul,await serial(()=>core('apply_agent'))); toast(`${install?'Eingerichtet':'Entfernt'}. Starten Sie ${p.name} neu.`) }catch(e){ trouble(e); if(!asked&&closed())return; ul.innerHTML=SEARCHING; await box('Das hat nicht geklappt',e?.message||String(e),''); if(openedAreas.has('agents'))await loadList('agents') }finally{ preparing=false; if(ul.isConnected&&$('#dlg').open)(b.isConnected?b:$(`[data-act=agent][data-v="${client}"]`))?.focus() } },
  async project(){ if(opening)return; opening=true; try{ await core('open_project_page') }catch(e){ await failed(e) }finally{ opening=false } },
  async savebackup(){ const file=await choose('save_backup',{stamp:stamp().slice(0,10)}); if(!file)return; $('#dlg').close(); await box('Die Sicherung ist gespeichert',{html:`<p>Mittagsband hat die Datei geprüft. Sie liegt hier:</p><p class="path">${esc(file)}</p>`},''); $('[data-act=settings]')?.focus() },
  async folder(){ if(opening)return; opening=true; try{ await core('open_data_folder') }catch(e){ await failed(e) }finally{ opening=false } },
  allcopies(){ allCopies=true; copyList(copies); $$('#copies li')[COPIES]?.querySelector('button')?.focus() },
  async delcopy(b){ if(opening)return; opening=true; const ul=$('#copies'), at=copies.findIndex(c=>c.name===b.dataset.v), c=copies[at];
    try{ if(!await box('Kopie löschen?',`Die Kopie vom ${when(c)} wird endgültig gelöscht. Ihre jetzige Planung bleibt, wie sie ist.`,'Löschen'))return;
      changedList('data',ul,await serial(()=>core('delete_copy',{name:c.name}))); toast('Die Kopie wurde gelöscht.'); if(!ul.isConnected)return; const left=$$('.del',ul); (left[Math.min(at,left.length-1)]||$('#set-co')).focus()
    /* Einen inzwischen geöffneten anderen Dialog unterbricht keine Meldung. */
    }catch(e){ if(!ul.isConnected&&$('#dlg').open){ trouble(e); toast('Die Kopie wurde nicht gelöscht.') }else await failed(e); if(openedAreas.has('data'))await loadList('data') }finally{ opening=false } },
  readcopy(b){ return A.restore(b,'read_copy',{name:b.dataset.v},'Die Kopie wird geprüft …') },
  async restore(b,command='choose_backup',args,text){ if(busy())return; const p=await choose(command,args,text); if(!p)return;
    const plan=p.replaces==='plan', broken=p.replaces==='unreadable';
    if(!await box('Sicherung einspielen?',{html:`<p>${plan?'<b>Die Sicherung ersetzt Ihre jetzige Planung vollständig.</b> Mittagsband legt vorher automatisch eine Kopie davon an.':broken?'<b>Die Sicherung tritt an die Stelle Ihrer jetzigen Planung, die Mittagsband nicht lesen kann.</b> Die unlesbare Datei bleibt erhalten.':'Mittagsband übernimmt die Planung aus dieser Datei.'}</p>${compare(p.backup,plan&&p.current)}<p class="path">${esc(p.file)}</p>`},'Einspielen',plan||broken?'bad':'main'))return core('discard_backup',{id:p.id});
    await serial(async()=>{ let kept; try{ kept=(await block('Die Sicherung wird eingespielt …',async()=>{ choosing=true; try{ return await core('restore_backup',{id:p.id,stamp:stamp()}) }finally{ choosing=false } })).kept }catch(e){ if(e.code!=='conflict')return failed(e); undone++; await resync(); return box('Nicht eingespielt',e.message,'') }
      $('#dlg').close(); Object.assign(U,{pid:'',step:1,q:'',fg:'',fh:'',wg:'',wh:'',ws:'',fail:null}); unfolded.clear(); unfoldedFor=''; await boot();
      const where=kept?`<p>${plan?'Ihre vorherige Planung':'Die unlesbare Datei'} liegt weiterhin hier:</p><p class="path">${esc(kept)}</p>`:'';
      if(S)await box('Die Sicherung ist eingespielt',where?{html:where}:'Sie können jetzt weiterarbeiten.','');
      else await box('Eingespielt, aber nicht geöffnet',{html:`<p>Die Sicherung ist eingespielt. Die Planung ließ sich danach aber nicht öffnen. ${esc(START.error?.message||'Bitte starten Sie Mittagsband neu.')}</p>${where}`},''); $('[data-act=settings]')?.focus() }) },
  async dely(b){ if(busy()||deleting)return; deleting=true; const y=+b.dataset.v, n=Object.keys(S.years[y]).length, all=S.periods.filter(p=>p.year===y); const done=await save('delete_school_year',{year:y},`Das Schuljahr ${yl(y)} wurde gelöscht.`,{title:`Schuljahr ${yl(y)} löschen?`,yes:'Löschen',text:l=>(all.length?`${all.length===1?'Die Periode':'Die Perioden'} ${quoted(all)} ${all.length===1?'wird':'werden'} mit allen Kursangeboten und Listen gelöscht. `:'')+(n?`Die Angaben zu ${pl(n,'Schüler','Schülern')} in diesem Schuljahr werden gelöscht. `:'')+(l.students?`${pl(l.students,'Schüler kommt danach nirgends mehr vor und wird','Schüler kommen danach nirgends mehr vor und werden')} ganz gelöscht.`:n?'Ihre Namen bleiben erhalten, weil andere Daten darauf verweisen.':'Darin sind keine Schüler erfasst.')}); deleting=false;
    if(done&&b.isConnected&&$('#dlg').open){ if(Object.keys(S.years).length)yearsDlg(); else $('#dlg').close() } },
  news(){studentDlg()}, stud(b){studentDlg(b.dataset.v)},
  ws(b){ U.ws=b.dataset.v; render(); $('.wf input')?.focus() }, wprev(){wmove(-1)}, wnext(){wmove(1)},
  wx(b){ const d=+b.dataset.d,i=+b.dataset.i,w=[...P().wishes[U.ws][d]]; w.splice(i,1); setWishes(d,w); $(`#w${d}-${i}`)?.focus() },
  async run(){ if(reloading())return; const p=P(), mine=epoch, gone=p.result?.leftover; if(p.result&&!await box('Neu verteilen?','Die bisherigen Listen werden durch neue ersetzt.'+(gone?` ${pl(gone,'bereits entfernter Schüler steht','bereits entfernte Schüler stehen')} nur noch darin und ${gone===1?'wird':'werden'} ganz gelöscht.`:''),'Neu verteilen'))return;
    if(U.busy||P()?.id!==p.id)return;
    /* Die Zustimmung gilt nur für die gezeigten Folgen. */
    if(outdated(mine))return A.run(); begun++; U.busy='run'; U.stop=false; U.fail=null; render(); $('[data-act=stop]')?.focus(); await queue;
    if(U.stop||outdated(mine)){ await finishRun(()=>{ U.busy=false }); caughtUp(); return U.stop?toast('Abgebrochen. Es wurde nichts geändert.'):reloading() }
    try{ const view=await core('allocate',{period:p.id}); await finishRun(()=>{ S=view; U.busy=false; U.step=5 }); toast('Alle Schüler sind verteilt.') }
    catch(e){ trouble(e); if(!await finishRun(()=>{ U.busy=false; if(e.code==='infeasible')U.fail=e.message }))($('[data-act=run]:not(:disabled)')||$('#main button'))?.focus();
      if(e.code==='canceled')toast('Abgebrochen. Es wurde nichts geändert.'); else if(e.code!=='infeasible')await failed(e) } caughtUp() },
  theme(){ setTheme(isDark()?'light':'dark') }, look(b){ setTheme(b.dataset.v) },
  stop(b){ b.disabled=true; b.textContent='Wird abgebrochen …'; halt() },
  lt(b){U.lt=b.dataset.v;render();$('[data-act=lt][aria-pressed=true]').focus()}, ld(b){U.ld=+b.dataset.v;render();$('[data-act=ld][aria-pressed=true]').focus()}, print(){ $('#print').innerHTML=printPages(); window.print() } };
/* Formulare zeigen gespeicherte Werte und schicken sie wieder mit. Läuft noch ein Auftrag, öffnen sie deshalb erst danach:
   Sonst schriebe das Formular den Wert von vorher zurück, oder ein Konflikt schlösse es samt Eingaben.
   „Verteilen“ nennte vorher womöglich zu wenig Folgen. Was es danach nicht mehr gibt, lässt sich auch nicht öffnen. */
const LATER=['newp','editp','newc','course','offer','news','stud','years','run']; let wanted;
async function afterSaving(b){ const mine=wanted={}, key=e=>JSON.stringify({...e.dataset}), target=key(b), where=()=>[epoch,U.pid,U.step].join(), at=where(), hint=setTimeout(()=>toast('Bitte warten Sie, bis alles gespeichert ist.'),400);
  while(jobs)await queue; clearTimeout(hint); const now=$$('[data-act]:not(:disabled)').find(e=>key(e)===target); if(now&&wanted===mine&&at===where()&&!leaving&&!$('dialog[open]'))A[now.dataset.act](now) }
document.addEventListener('click',e=>{ if(e.target.closest('[data-part]'))return; const b=e.target.closest('[data-act]'); if(!b)return; if(!LATER.includes(b.dataset.act))return A[b.dataset.act](b);
  if(!reloading())jobs?afterSaving(b):A[b.dataset.act](b) });
document.addEventListener('change',async e=>{ const t=e.target;
  if(t.dataset.part){ const k=t.dataset.part,on=t.checked; await save('set_participation',{period:U.pid,student:k,included:on},`${full(k)} nimmt ${on?'':'nicht mehr '}teil.`)||$('#rows')&&rows(); $(`[data-part="${CSS.escape(k)}"]`)?.focus() }
  if(t.id==='fg'){U.fg=t.value;rows()} if(t.id==='fh'){U.fh=t.value;rows()} if(t.id==='wg'){U.wg=t.value;wfilter()} if(t.id==='wh'){U.wh=t.value;wfilter()} if(t.id==='wo'){U.open=t.checked;wlist()} });
document.addEventListener('input',e=>{ const t=e.target; if(t.id==='q'){U.q=t.value;rows()} if(t.id==='wq'){U.wq=t.value;wlist()} if(t.dataset.cb)cbOpen(t) });
document.addEventListener('focusin',e=>{ if(e.target.dataset?.cb)e.target.select() });
document.addEventListener('focusout',e=>{ if(e.target.dataset?.cb)cbClose() });
document.addEventListener('mousedown',e=>{ if(e.target.dataset?.cb&&!CB)setTimeout(()=>{if(document.activeElement===e.target)cbOpen(e.target,true)}) });
document.addEventListener('contextmenu',e=>{ if(!e.target.matches('input'))e.preventDefault() });
document.addEventListener('keydown',e=>{ const t=e.target; if((e.ctrlKey||e.metaKey)&&e.key.toLowerCase()==='p'){ e.preventDefault(); if(!$('dialog[open]')&&S&&P()&&U.step===5&&P().result)A.print() } if(!t.dataset?.cb)return; const li=$$('.cb li[data-o]:not([aria-disabled])'), i=li.findIndex(x=>x.classList.contains('on'));
  if(e.key==='ArrowDown'||e.key==='ArrowUp'){ e.preventDefault(); if(!CB)return cbOpen(t,true); if(!li.length)return; li[i]?.classList.remove('on'); li[i]?.setAttribute('aria-selected','false'); const n=li[(i+(e.key==='ArrowDown'?1:-1)+li.length)%li.length]; n.classList.add('on'); n.setAttribute('aria-selected','true'); t.setAttribute('aria-activedescendant',n.id); CB.moved=true; n.scrollIntoView({block:'nearest'}) }
  if(e.key==='Enter'){ e.preventDefault(); if(CB&&li[i]&&(CB.moved||t.value.trim()))cbPick(li[i].dataset.o); else { cbClose(); const f=$$('.wf input'); (f.slice(f.indexOf(t)+1).find(x=>!x.disabled)||$('#wnext')).focus() } }
  if(e.key==='Escape')cbClose() });
for(const d of $$('dialog'))d.addEventListener('close',caughtUp);

boot();
