// KI-Agenten in den Einstellungen: node tests/einstellungen.mjs <programm> <ausgabeordner>
// Nur Linux. Shellskripte spielen `claude` und `codex`; echte Agenten und ihre Einstellungen bleiben außen vor.
import {open} from './webdriver.mjs';
import {execFileSync,spawn} from 'node:child_process'; import {fileURLToPath} from 'node:url';
import fs from 'node:fs'; import os from 'node:os'; import path from 'node:path';
const [binary,out]=process.argv.slice(2); fs.mkdirSync(out,{recursive:true});
let bad=0; const check=(label,ok,extra='')=>{ if(!ok)bad++; console.log((ok?'OK    ':'FEHLER')+' '+label+(extra===''?'':` (${extra})`)) };
const root=fs.mkdtempSync(path.join(os.tmpdir(),'mittagsband-einstellungen-')), at=(...p)=>path.join(root,...p), dir=at('Meine Planung');
for(const name of ['agenten','home','programm','xdg'])fs.mkdirSync(at(name));
const program=at('programm','mittagsband-desktop'), server=at('programm','mittagsband-mcp'); fs.copyFileSync(binary,program); fs.chmodSync(program,0o755);
/* Beide merken sich Programm und Optionen im eigenen Ausgabeformat und halten jeden Aufruf fest. */
/* Den Eintrag von Claude Code liest Mittagsband selbst aus `.claude.json`. */
const file=name=>at('home',name==='claude'?'.claude.json':'config.toml'), agent=(name,skip,entry)=>fs.writeFileSync(at('agenten',name),`#!/bin/sh
e='${file(name)}'; echo "$*" >> '${at('home',name)}-aufrufe'; sleep "$(cat '${at('home','pause')}' 2>/dev/null || echo 0)"
case "$2" in
get) [ -f "$e" ] || { echo 'No MCP server named "mittagsband"' >&2; exit 1; }; cat "$e";;
add-json) { printf '{"mcpServers":{"mittagsband":'; cat; printf '}}'; } > "$e";;
add) [ -f '${at('home','stoerung')}' ] && { echo 'Einstellungen gesperrt' >&2; exit 1; }; shift ${skip}; c=$1; shift; ${entry} > "$e";;
remove) rm "$e";;
esac
`,{mode:0o755});
agent('claude',6,`printf '{"mcpServers":{"mittagsband":{"command":"%s","args":["%s","%s"]}}}' "$c" "$1" "$2"`); agent('codex',4,`printf '{"transport":{"command":"%s","args":["%s","%s"]}}' "$c" "$1" "$2"`);
const entry=name=>fs.existsSync(file(name))?fs.readFileSync(file(name),'utf8'):'', changes=name=>(fs.existsSync(at('home',name+'-aufrufe'))?fs.readFileSync(at('home',name+'-aufrufe'),'utf8'):'').split('\n').filter(l=>l&&!l.startsWith('mcp get'));
Object.assign(process.env,{PATH:at('agenten')+':'+process.env.PATH,HOME:at('home'),CLAUDE_CONFIG_DIR:at('home'),CODEX_HOME:at('home'),XDG_CACHE_HOME:at('xdg'),XDG_CONFIG_HOME:at('xdg'),XDG_DATA_HOME:at('xdg')});
/* Der nachgebildete Desktop meldet erst keine Vorliebe, später Dunkel und wieder Hell. */
const desktop=spawn('python3',[fileURLToPath(new URL('portal.py',import.meta.url))],{stdio:['pipe','pipe','inherit']}), prefers=n=>desktop.stdin.write(n+'\n');
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
let a; const row=name=>`[...document.querySelectorAll('#agents li')].find(l=>l.querySelector('b')?.textContent.startsWith('${name}'))`, says=(name,text)=>a.until(`${row(name)}?.textContent.includes('${text}')`,`${name}: ${text}`), ask=()=>a.until(`document.querySelector('#ask').open`,'Rückfrage'), asked=()=>a.run(`return document.querySelector('#ask').innerText`), settings=async()=>{ await a.click('Einstellungen'); await a.until(`document.querySelectorAll('#agents button').length>=2`,'Agenten erkannt') };
try{
  await new Promise((done,fail)=>{ desktop.stdout.once('data',done); desktop.once('error',fail); desktop.once('exit',()=>fail(Error('Portal nicht gestartet'))) }); desktop.stdout.resume();
  a=await open(program,['--data-dir',dir]); await a.until(`document.querySelector('#main button')`,'Startansicht');
  await settings(); await says('Claude Code','Nicht eingerichtet'); await says('Codex','Nicht eingerichtet'); check('Datenschutzhinweis steht vor den Programmen',await a.run(`return document.querySelector('#privacy').checkVisibility()&&document.querySelector('#privacy').textContent.includes('Schule')`)); check('Kein seitlicher Überlauf',await a.run(`const d=document.querySelector('#dlg .dc'); return d.scrollWidth<=d.clientWidth`)); await a.shot(out+'/einstellungen-1.png');
  /* Echte Taste: Ohne Bedienung fasst WebKit offene Dialoge zusammen, ein Escape schließt dann alle. */
  await a.run(`document.querySelector('#agents button').focus()`); await a.keys('Enter'); await ask(); check('Fehlt der Server, nennt eine Meldung den Ort',(await asked()).includes(server)); await a.keys('Escape'); await a.until(`!document.querySelector('#ask').open`,'Meldung geschlossen'); check('Escape schließt nur die Meldung',await a.run(`return document.querySelector('#dlg').open`)); fs.writeFileSync(server,''); await says('Claude Code','Nicht eingerichtet');
  for(const [id,name] of [['claude','Claude Code'],['codex','Codex']]){
    await a.click('Einrichten …: '+name,'#agents'); await ask(); const text=await asked(); check(`${name}: Rückfrage nennt Datenschutz, Befehl und Ordner`,['Schule','mcp add',server,dir].every(t=>text.includes(t))); check(`${name}: Fokus auf „Abbrechen“`,await a.run(`return document.activeElement.textContent==='Abbrechen'`)); await a.shot(`${out}/einstellungen-2-${id}.png`);
    await a.keys('Enter'); await a.until(`!document.querySelector('#ask').open`,'abgebrochen'); check(`${name}: Abbrechen ändert nichts`,changes(id).length===0&&!entry(id)); await a.until(`!opening`,'bereit');
    await a.click('Einrichten …: '+name,'#agents'); await ask(); await a.click('Einrichten','#ask'); await says(name,'Eingerichtet'); check(`${name}: Server und Planung eingetragen`,entry(id).includes(server)&&entry(id).includes(dir)); await a.until(`!opening`,'bereit'); check(`${name}: Fokus bleibt beim Programm`,await a.run(`return document.activeElement.getAttribute('aria-label')?.startsWith('Entfernen …: ${name}')`)) }
  await a.shot(out+'/einstellungen-3-fertig.png'); await a.keys('Escape'); await a.until(`!document.querySelector('#dlg').open`,'geschlossen'); check('Fokus steht wieder auf „Einstellungen“',await a.run(`return document.activeElement.dataset.act==='settings'`));
  /* Verschobenes Programm: Der alte Eintrag wird ersetzt, eine Störung dabei gemeldet. */
  fs.writeFileSync(file('claude'),'{"mcpServers":{"mittagsband":{"command":"/alt/mittagsband-mcp"}}}'); await settings(); await says('Claude Code','fehlt dort'); fs.writeFileSync(at('home','stoerung'),''); await a.click('Neu einrichten …: Claude Code','#agents'); await ask(); check('Ersetzen nennt den bisherigen Eintrag',(await asked()).includes('/alt/mittagsband-mcp')); await a.shot(out+'/einstellungen-4-ersetzen.png'); await a.click('Einrichten','#ask'); await a.until(`document.querySelector('#ask').innerText.includes('wiederhergestellt')`,'Meldung zur Störung'); await a.shot(out+'/einstellungen-5-stoerung.png'); await a.keys('Escape'); await says('Claude Code','fehlt dort'); check('Nach einer Störung steht der alte Eintrag wieder da',entry('claude').includes('/alt/')); fs.rmSync(at('home','stoerung')); await a.until(`!opening`,'bereit');
  await a.click('Entfernen …: Claude Code','#agents'); await ask(); await a.click('Abbrechen','#ask'); await a.until(`!opening`,'bereit'); check('Nach Abbrechen steht der Fokus auf dem benutzten Schalter',await a.run(`return document.activeElement.getAttribute('aria-label')==='Entfernen …: Claude Code'`));
  fs.writeFileSync(at('home','pause'),'1'); await a.run(`document.querySelector('#agents [data-v=codex]').focus()`); await a.keys('Enter'); await a.run(`document.querySelector('#dlg').close()`); await a.until(`!opening`,'bereit'); check('Keine Rückfrage nach dem Schließen der Einstellungen',await a.run(`return !document.querySelector('#ask').open`)); fs.rmSync(at('home','pause')); await settings(); await says('Codex','Eingerichtet');
  await a.click('Entfernen …: Codex','#agents'); await ask(); await a.click('Entfernen','#ask'); await says('Codex','Nicht eingerichtet'); check('Entfernt',!entry('codex'));
  check('Es entsteht keine Planung und kein Protokoll',!fs.existsSync(dir));
  /* Darstellung: Dialog und Schalter oben rechts, gespeichert ohne Planung und beim nächsten Start wieder da. */
  const look=()=>a.run(`return [document.documentElement.dataset.theme,getComputedStyle(document.body).backgroundColor,document.querySelector('#dlg [data-act=look][aria-pressed=true]')?.textContent].join()`), shows=(want,label)=>a.until(`document.documentElement.dataset.theme==='${want}'`,label).then(()=>check(label,true)), config=path.join(dir,'config.toml');
  const kept=async want=>{ for(let i=0;i<80;i++){ if(fs.existsSync(config)&&fs.readFileSync(config,'utf8').includes(`theme = "${want}"`))return true; await sleep(25) } return false };
  check('Darstellung folgt anfangs dem System',await look()==='light,rgb(255, 255, 255),System',await look());
  prefers(1); await shows('dark','System: Desktop wird dunkel'); prefers(2); await shows('light','System: Desktop wird hell');
  await a.click('Dunkel','#dlg'); check('Dunkel gilt sofort',await look()==='dark,rgb(22, 28, 39),Dunkel',await look()); check('Dunkel ist gespeichert, sonst entsteht nichts',await kept('dark')&&fs.readdirSync(dir).join()==='config.toml',fs.existsSync(dir)?fs.readdirSync(dir).join():''); await a.shot(out+'/einstellungen-6-dunkel.png'); await a.close(); a=null;
  fs.writeFileSync(config,'# meins\n'+fs.readFileSync(config,'utf8')); a=await open(program,['--data-dir',dir]); await a.until(`document.querySelector('#main button')&&START.file`,'Startansicht'); check('Dunkel gilt nach dem Neustart',(await look()).startsWith('dark,')); await a.shot(out+'/einstellungen-7-start-dunkel.png');
  prefers(1); prefers(2); await a.sleep(300); check('Eine feste Wahl bleibt bei Änderungen des Desktops',(await look()).startsWith('dark,'));
  /* Echte Tasten: Der Schalter folgt auf die Seitenleiste. */
  await a.run(`[...document.querySelectorAll('nav button,nav a')].filter(b=>b.checkVisibility()&&!b.disabled).at(-1).focus()`); await a.keys('Tab'); check('Tab führt zum Schalter',await a.run(`return document.activeElement.id==='theme'&&document.querySelector('#theme').checkVisibility()`)); await a.keys('Space'); await shows('light','Leertaste schaltet auf Hell'); check('Schalter oben rechts wechselt',(await look()).startsWith('light,')&&await kept('light')&&fs.readFileSync(config,'utf8').startsWith('# meins\n')); check('Der Schalter nennt den nächsten Wechsel',await a.run(`return document.querySelector('#theme').getAttribute('aria-label')==='Zur dunklen Darstellung wechseln'`));
  await a.click('Einstellungen'); check('Einstellungen zeigen die Wahl des Schalters',(await look()).endsWith(',Hell')); await a.click('System','#dlg'); check('Zurück zu System',await kept('system')); prefers(1); await shows('dark','Nach der Rückkehr gilt wieder der Desktop'); await a.close(); a=null;
  a=await open(program,['--data-dir',dir]); await a.until(`document.querySelector('#main button')`,'Startansicht'); check('Bei dunklem Desktop startet System dunkel',(await look()).startsWith('dark,'));
  /* Echtes Schließen über den Fensterrahmen, während die letzte Wahl noch auf das Speichern wartet. */
  await a.run(`themes=new Promise(r=>setTimeout(r,3000)); setTheme('light')`); execFileSync('xdotool',['search','--onlyvisible','--name','^Mittagsband$','windowactivate','--sync']); execFileSync('xdotool',['key','alt+F4']); check('Die Wahl ist beim Schließen noch nicht gespeichert',!fs.readFileSync(config,'utf8').includes('theme = "light"'));
  let shut=false; for(let i=0;i<150&&!shut;i++){ await sleep(100); shut=await a.run('return false').catch(()=>true) } check('Fenster schließt von selbst',shut); await a.close().catch(()=>{}); a=null; check('Beim Schließen ist die letzte Wahl gespeichert',fs.readFileSync(config,'utf8').includes('theme = "light"'));
  a=await open(program,['--beispiele','5']); await a.until(`document.querySelector('#rows tr')`,'Beispieldaten'); const before=changes('claude').length; await a.click('Einstellungen'); await a.until(`document.querySelector('#dlg').innerText.includes('Mit Beispieldaten')`,'Hinweis bei Beispieldaten'); check('Mit Beispieldaten startet kein Agent',changes('claude').length===before&&await a.run(`return !document.querySelector('#agents')`));
}catch(e){ check(e.message,false); await a?.shot(out+'/fehler.png').catch(()=>{}) }
await a?.close().catch(()=>{}); desktop.kill();
/* WebKit schreibt beim Beenden womöglich noch in seinen Cache. `maxRetries` genügt nicht: Node leert den Ordner dabei nur einmal. */
for(let i=0;;i++)try{ fs.rmSync(root,{recursive:true,force:true}); break }catch(e){ if(i===50)throw e; await sleep(100) }
console.log(bad?`${bad} Prüfung(en) fehlgeschlagen`:'Alle Prüfungen bestanden'); process.exit(bad?1:0);
