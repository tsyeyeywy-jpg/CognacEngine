const {contextBridge,ipcRenderer}=require("electron");
// Only expose the one-way stream. No filesystem or generic IPC access from the page.
contextBridge.exposeInMainWorld("cognacDesktop",{
  mounted(){ipcRenderer.send("cognac-mounted");},
  onPlay(callback){ipcRenderer.on("cognac-play",()=>callback());},
  subscribe(callback){
    const listener=(_,event)=>callback(event);
    ipcRenderer.on("cognac-event",listener);
    return ()=>ipcRenderer.removeListener("cognac-event",listener);
  }
});
