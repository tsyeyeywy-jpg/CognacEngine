// The bundled window speaks the same framed protocol as the original native host.
const {app,BrowserWindow,session,dialog,screen,ipcMain} = require("electron");
const {spawn} = require("node:child_process");
const fs = require("node:fs");
const path = require("node:path");
const root = app.isPackaged ? path.resolve(process.resourcesPath,"../../..") : path.resolve(__dirname,"../..");
const page = "https://cognac.local/";
const args = process.argv.slice(app.isPackaged?1:2);
let win,child,closing=false,asking=false,ready=false,seq=0;
const pending=new Map();
let pendingPlay=args.includes("--play"),mounted=false;
function dispatchPlay(){
  if(mounted && pendingPlay && !closing && !args.includes("--no-run")){
    pendingPlay=false;
    win.webContents.send("cognac-play");
  }
}
ipcMain.on("cognac-mounted",event=>{
  if(event.sender!==win?.webContents||closing||!ready)return;
  if(!mounted && child.stdin.writable)child.stdin.write("CTL mounted\n");
  mounted=true;
  dispatchPlay();
});
app.setAppUserModelId("Cognac.Engine.Launcher");
app.setPath("userData",path.join(process.env.APPDATA||app.getPath("appData"),args.includes("--no-run")?"Cognac Preview":app.isPackaged?"Cognac Desktop":"Cognac Launcher"));
if(!app.requestSingleInstanceLock())app.quit();
else {
  app.on("second-instance",(_event,argv)=>{
    if(argv.includes("--play")){pendingPlay=true;dispatchPlay();}
    if(win && !win.isDestroyed()){win.restore();win.show();win.focus();}
  });
  app.whenReady().then(start).catch(fail);
}

function fail(error){
  if(closing)return;
  dialog.showErrorBox("Cognac Launcher",String(error.message||error));
  shutdown();
}
function shutdown(){
  closing=true;
  for(const resolve of pending.values())resolve(new Response(null,{status:503}));
  pending.clear();
  if(child?.stdin.writable)child.stdin.end();
  if(win && !win.isDestroyed())win.hide();
  const quit=()=>{if(win && !win.isDestroyed())win.destroy();app.quit();};
  if(child?.pid && child.exitCode===null){
    const timer=setTimeout(quit,8000);
    child.once("exit",()=>{clearTimeout(timer);quit();});
  }else quit();
}
async function request(req){
  const url=new URL(req.url);
  if(url.origin+"/"!==page || !["GET","POST"].includes(req.method))return new Response(null,{status:403});
  const target=Buffer.from(url.pathname+url.search);
  const body=Buffer.from(await req.arrayBuffer());
  if(target.length>4096 || body.length>65536)return new Response(null,{status:413});
  if(closing || !ready)return new Response(null,{status:503});
  const id=++seq;
  const header=Buffer.from("REQ "+id+" "+req.method+" "+target.length+" "+body.length+"\n");
  return new Promise(resolve=>{
    pending.set(id,resolve);
    child.stdin.write(Buffer.concat([header,target,body]));
  });
}

function control(line){
  if(line==="CTL ready"){
    ready=true;
    win.loadURL(page).catch(fail);
  }else if(line==="CTL exit")shutdown();
  else if(line.startsWith("CTL busy ") && asking){
    asking=false;
    if(line.endsWith("1")){
      const ru=app.getLocale().startsWith("ru");
      const stay=dialog.showMessageBoxSync(win,{type:"warning",defaultId:0,cancelId:0,
        buttons:ru?["Остаться","Выйти"]:["Stay","Quit"],
        message:ru?"Игра или задача ещё выполняется. Закрыть лаунчер?":"A game or task is still running. Close the launcher?"});
      if(stay===0)return;
    }
    shutdown();
  }
}

// A single frame can span many reads. Allocate the payload once, including for large /media responses.
let header="",frame=null;
function receive(bytes){
  while(bytes.length && !closing){
    if(!frame){
      const end=bytes.indexOf(10);
      header+=bytes.toString("ascii",0,end<0?bytes.length:end);
      if(header.length>256)throw Error("Invalid Cognac header");
      if(end<0)return;
      bytes=bytes.subarray(end+1);
      const line=header;
      header="";
      if(line.startsWith("CTL ")){control(line);continue;}
      const [type,id,status,n,m]=line.split(" ");
      const size=type==="EVT"?Number(id):Number(n)+Number(m);
      if(!["EVT","RES"].includes(type)||!Number.isSafeInteger(size)||size<0||size>128*1024*1024)
        throw Error("Invalid Cognac response");
      frame={type,id:+id,status:+status,n:+n,buf:Buffer.alloc(size),pos:0};
    }
    const count=bytes.copy(frame.buf,frame.pos);
    frame.pos+=count;bytes=bytes.subarray(count);
    if(frame.pos<frame.buf.length)return;
    const {type,id,status,n,buf}=frame;
    frame=null;
    if(type==="EVT"){
      win.webContents.send("cognac-event",JSON.parse(buf.toString()));
    }else{
      const resolve=pending.get(id);
      pending.delete(id);
      if(!resolve)continue;
      const headers=new Headers();
      for(const row of buf.toString("latin1",0,n).split("\r\n")){
        const colon=row.indexOf(":");
        if(colon>0)headers.append(row.slice(0,colon),row.slice(colon+1).trim());
      }
      resolve(new Response([204,205,304].includes(status)?null:buf.subarray(n),{headers,status}));
    }
  }
}

function start(){
  const ses=session.defaultSession;
  ses.protocol.handle("https",request);
  ses.setPermissionRequestHandler((contents,permission,cb)=>cb(permission==="notifications" && contents===win?.webContents));
  ses.on("will-download",e=>e.preventDefault());
  const {width,height}=screen.getPrimaryDisplay().workAreaSize;
  win=new BrowserWindow({
    width:Math.min(1480,width),height:Math.min(932,height),
    minWidth:Math.min(width,740),minHeight:Math.min(height,500),show:false,
    title:"Cognac Launcher",backgroundColor:"#0b0c0f",autoHideMenuBar:true,
    icon:path.join(root,"launcher/cognac/web/img/desktop.ico"),
    titleBarStyle:"hidden",titleBarOverlay:{color:"#00000000",symbolColor:"#ebedf2",height:44},
    webPreferences:{sandbox:true,nodeIntegration:false,contextIsolation:true,
      preload:path.join(__dirname,"preload.cjs"),webviewTag:false,devTools:!app.isPackaged}
  });
  win.removeMenu();
  win.webContents.setWindowOpenHandler(()=>({action:"deny"}));
  win.webContents.on("will-navigate",(event,url)=>{if(!url.startsWith(page))event.preventDefault();});
  win.webContents.on("render-process-gone",(_,d)=>fail(Error("Cognac UI: "+d.reason)));
  win.once("ready-to-show",()=>win.show());
  win.on("close",e=>{
    if(closing || !ready){child?.stdin.end();closing=true;return;}
    e.preventDefault();
    if(!asking){asking=true;child.stdin.write("QRY busy\n");}
  });
  const options=[];
  for(let i=0;i<args.length;i++){
    if(args[i]==="--no-run")options.push(args[i]);
    else if(["--settings-dir","--runtime","--repo"].includes(args[i])&&args[i+1])options.push(args[i],args[++i]);
  }
  const python=path.join(root,"python/python.exe");
  const interpreter=app.isPackaged||fs.existsSync(python)?python:"python";
  const logDir=path.join(app.getPath("userData"),"logs");
  fs.mkdirSync(logDir,{recursive:true});
  const fd=fs.openSync(path.join(logDir,"launcher-start.log"),"w");
  child=spawn(interpreter,["-X","utf8","-I","-B",path.join(root,"launcher/cognac/pipe.py"),...options],
    {cwd:root,windowsHide:true,stdio:["pipe","pipe",fd],
     env:{...process.env,COGNAC_DESKTOP_LANGUAGE:app.getSystemLocale()}});
  fs.closeSync(fd);
  child.on("error",fail);
  child.stdin.on("error",fail);
  child.stdout.on("data",buf=>{try{receive(buf);}catch(e){fail(e);}});
  child.on("exit",code=>{if(!closing)fail(Error("Cognac backend ("+code+")\n"+logDir));});
}
