// KI-Agenten in den Einstellungen: node tests/einstellungen.mjs <programm> <ausgabeordner>
// Nur Linux. Shellskripte spielen `claude` und `codex`; echte Agenten und ihre Einstellungen bleiben außen vor.
import {open} from './webdriver.mjs';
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
let a; const row=name=>`[...document.querySelectorAll('#agents li')].find(l=>l.querySelector('b')?.textContent.startsWith('${name}'))`, says=(name,text)=>a.until(`${row(name)}?.textContent.includes('${text}')`,`${name}: ${text}`), ask=()=>a.until(`document.querySelector('#ask').open`,'Rückfrage'), asked=()=>a.run(`return document.querySelector('#ask').innerText`), settings=async()=>{ await a.click('Einstellungen'); await a.until(`document.querySelectorAll('#agents button').length>=2`,'Agenten erkannt') };
try{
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
  check('Es entsteht keine Planung und kein Protokoll',!fs.existsSync(dir)); await a.close(); a=null;
  a=await open(program,['--beispiele','5']); await a.until(`document.querySelector('#rows tr')`,'Beispieldaten'); const before=changes('claude').length; await a.click('Einstellungen'); await a.until(`document.querySelector('#dlg').innerText.includes('Mit Beispieldaten')`,'Hinweis bei Beispieldaten'); check('Mit Beispieldaten startet kein Agent',changes('claude').length===before&&await a.run(`return !document.querySelector('#agents')`));
}catch(e){ check(e.message,false); await a?.shot(out+'/fehler.png').catch(()=>{}) }
await a?.close().catch(()=>{}); /* WebKit schreibt beim Beenden womöglich noch in seinen Cache. */ fs.rmSync(root,{recursive:true,force:true,maxRetries:10,retryDelay:100}); console.log(bad?`${bad} Prüfung(en) fehlgeschlagen`:'Alle Prüfungen bestanden'); process.exit(bad?1:0);
