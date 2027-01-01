// Kleiner WebDriver-Client ohne npm-Pakete für das echte Programmfenster.
// Linux: WebKitWebDriver direkt. Windows: tauri-driver mit msedgedriver.
import {execFileSync,spawn} from 'node:child_process';
import fs from 'node:fs';

const sleep=ms=>new Promise(r=>setTimeout(r,ms));
const KEYS={Enter:'\uE007',Tab:'\uE004',Escape:'\uE00C',ArrowUp:'\uE013',ArrowDown:'\uE015',PageDown:'\uE00F',End:'\uE010',Space:' ',Shift:'\uE008'};

export async function open(binary,args=[]){
  const linux=process.platform==='linux', port=4444+process.pid%500;
  const driver=linux?spawn('WebKitWebDriver',['--port='+port],{stdio:'ignore',env:{...process.env,TAURI_WEBVIEW_AUTOMATION:'true'}})
    :spawn('tauri-driver',['--port',String(port),'--native-port',String(port+500)],{stdio:'inherit'});
  const ended=new Promise(r=>driver.once('exit',r));
  const base=`http://127.0.0.1:${port}`;
  const call=async(method,path,body)=>{ const r=await fetch(base+path,{method,headers:{'content-type':'application/json'},body:body&&JSON.stringify(body)}); const v=(await r.json()).value; if(!r.ok)throw Error(`${path}: ${v.error} ${v.message}`); return v };
  for(let i=0;;i++){ try{ await call('GET','/status'); break }catch(e){ if(i>50)throw e; await sleep(100) } }
  const options=linux?{'webkitgtk:browserOptions':{binary,args}}:{'tauri:options':{application:binary,args}};
  const {sessionId}=await call('POST','/session',{capabilities:{alwaysMatch:options}}), s=`/session/${sessionId}`;
  const app={
    sleep, call:(m,p,b)=>call(m,s+p,b),
    run:(code,...a)=>call('POST',s+'/execute/sync',{script:code,args:a}),
    /** Echte Tastenanschläge an das fokussierte Feld. */
    async keys(...list){ const actions=[]; for(const k of list)for(const c of KEYS[k]?[KEYS[k]]:[...k])actions.push({type:'keyDown',value:c},{type:'keyUp',value:c}); await call('POST',s+'/actions',{actions:[{type:'key',id:'k',actions}]}) },
    async shiftTab(){ await call('POST',s+'/actions',{actions:[{type:'key',id:'k',actions:[{type:'keyDown',value:KEYS.Shift},{type:'keyDown',value:KEYS.Tab},{type:'keyUp',value:KEYS.Tab},{type:'keyUp',value:KEYS.Shift}]}]}) },
    async until(code,label,ms=8000){ const end=Date.now()+ms; for(;;){ if(await app.run('return !!('+code+')'))return; if(Date.now()>end)throw Error('Nicht eingetreten: '+label); await sleep(25) } },
    async click(text,root='body'){ const ok=await app.run(`const b=[...document.querySelector(arguments[1]).querySelectorAll('button,label')].find(b=>(b.getAttribute('aria-label')||b.textContent).trim().startsWith(arguments[0])); if(!b)return false; b.focus(); b.click(); return true`,text,root); if(!ok)throw Error('Kein Bedienelement: '+text) },
    /** Echter Mausklick in die Mitte des Elements. */
    async mouse(selector){ const [x,y]=await app.run(`const r=document.querySelector(arguments[0]).getBoundingClientRect(); return [Math.round(r.x+r.width/2),Math.round(r.y+r.height/2)]`,selector); await call('POST',s+'/actions',{actions:[{type:'pointer',id:'m',parameters:{pointerType:'mouse'},actions:[{type:'pointerMove',duration:0,x,y},{type:'pointerDown',button:0},{type:'pointerUp',button:0}]}]}) },
    async shot(file){ await sleep(150); fs.writeFileSync(file,Buffer.from(await call('GET',s+'/screenshot'),'base64')) },
    /** Schließen wie am Fensterrahmen, nur Linux. Kurz nach dem Start kommt die Taste manchmal in der Seite an statt bei der Fensterverwaltung.
        Nur dann wird sie wiederholt: Auf gut Glück träfe sie womöglich ein fremdes Fenster. */
    async altF4(id){ for(let i=0;i<5;i++){ await app.run(`if(window.__f4===undefined)addEventListener('keydown',e=>{ if(e.key==='F4')__f4=true },true); window.__f4=false`);
      execFileSync('xdotool',id?['windowactivate','--sync',id]:['search','--onlyvisible','--name','^Mittagsband$','windowactivate','--sync']); execFileSync('xdotool',['key','alt+F4']);
      await sleep(400); if(!await app.run('return __f4').catch(()=>false))return } throw Error('Alt+F4 erreicht die Fensterverwaltung nicht') },
    /** Auf das Ende warten: Die nächste Sitzung nutzt denselben Port. */
    async close(){ try{ await call('DELETE',s) }finally{ driver.kill(); await ended } } };
  return app;
}
