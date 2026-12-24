import {t as localText} from "../i18n.js";
import {safeStart} from "../cognac.js";
export default {
  id:"health",
  async mount(el,ctx){
    const {ui,api,signal}=ctx,{h,button}=ui;
    const items=h("div"),status=h("span",{role:"status"}),active=ctx.state().app.can_run&&!ctx.state().app.isolated;
    async function report(){
      const job=await ctx.trackJob((await api.post("/api/maintenance/report",{})).job);
      if(job.state!=="done")throw new Error(job.error||localText("No report created"));
      if(!signal.aborted){
        const result=await api.post("/api/maintenance/report/save",{});
        if(result.saved)ctx.toast("Report saved · "+result.saved,"ok");
      }
    }
    el.append(ui.pageHeader({title:localText("Diagnostics"),actions:[
      button({label:localText("Check it out"),icon:"refresh",onClick:()=>load(true)}),
      button({label:localText("Save the report"),icon:"download",disabled:!active,onClick:report})]}),status,items);
    function row(label,text,state,id){
      return h("div",{class:"ve-row"},ctx.icon(state==="warn"?"alert":state==="ok"?"check-circle":"info",
        {class:state==="warn"?"attention":state==="ok"?"pass":"muted"}),
        h("div",{class:"ve-copy"},h("strong",{},label),h("small",{class:"selectable"},text)),
        id?button({label:({settings:localText("Settings"),logs:localText("Log"),components:localText("Components"),graphics:localText("Graphics"),shaders:localText("Shaders")})[id],size:"s",onClick:()=>ctx.go(id)}):null);
    }
    async function load(fresh){
      status.textContent=localText("Checking in…");
      const [pc,lib,runs,logs,f]=await Promise.all(["runtimes/pc","components/list","runner/history","runner/log","runner/preflight"]
        .map(id=>api.get(id,{refresh:fresh?1:0,fresh:fresh?1:0,limit:id==="runner/log"?400:4},{signal})));
      const section=(label,rows)=>h("section",{class:"ve-panel"},h("div",{class:"ve-head"},h("strong",{},label)),rows);
      const found=lib.items.filter(x=>x.required&&!x.ok);
      status.textContent=f.refusal||f.describe_error||(found.length?localText("Libraries need to be restored"):localText("Launch verification complete"));
      const checks=(pc.checks||[]).map(c=>row(c.label,c.text,c.state,c.state!=="warn"?null:
        /folder|game-play/i.test(c.label)?"settings":/cache|shader/i.test(c.label)?"shaders":/flatteringly/i.test(c.label)?"graphics":null));
      const deps=lib.items.filter(x=>x.required||x.size).map(x=>row(x.title,x.ok?localText("SHA-256 coincidentally")+(x.signers.length?" · "+x.signers.join(", "):""):
        localText("Check the files · ")+[...x.changed,...x.missing].join(", "),x.ok?"ok":"warn",x.ok?null:"components"));
      const text=(logs.lines||[]).map(x=>x.text||x.line||x).join("\n");
      const advice=[];
      if(/DXGI_ERROR_DEVICE_(HUNG|REMOVED|RESET)|0x887A000[567]/i.test(text))advice.push(row(localText("The device DirectX lost"),localText("Check the driver GPU and return normal frequencies. Re-start safe mode."),"warn","logs"));
      if(/0xc0000135|cannot find .*dll|module could not be found/i.test(text))advice.push(row(localText("No library found"),localText("Check the completeness of the libraries and Visual C++ x64."),"warn","components"));
      if(/E_OUTOFMEMORY|0x8007000e/i.test(text))advice.push(row(localText("Lack of memory"),localText("Close the extra programs and reduce the scale of the render."),"warn","graphics"));
      if(!pc.active)checks.push(row(localText("Build Cognac"),localText("Select the folder of the installed assembly."),"note","settings"));
      if(!f.game_exe_present&&!checks.some(x=>x.textContent.includes(localText("Game files"))))checks.unshift(row(localText("Game files"),localText("Specify the game folder in the settings."),"warn","settings"));
      const history=runs.runs.map(r=>row(new Date(r.when*1000).toLocaleString(document.documentElement.lang || "en"),[r.profile_name,r.verdict_text||r.verdict].filter(Boolean).join(" · "),r.good?"ok":"warn","logs"));
      items.replaceChildren(section(localText("System and launch"),checks),section(localText("Integrity of components"),deps.length?deps:[row(localText("No data"),localText("Check the selected assembly."),"note","settings")]),
        section(localText("Sessions and errors"),advice.concat(history.length?history:[row(localText("History is empty"),localText("After the first launch, the result will appear here."),"note","logs")])),
        h("div",{class:"ve-actions"},button({label:localText("Secure launch"),icon:"shield",disabled:!active||!pc.active||!!f.refusal,onClick:()=>safeStart(api,ui)}),
          button({label:localText("Restore profile"),icon:"history",disabled:!pc.active,onClick:()=>ctx.go("graphics",["history"])})));
    }
    await load(false);
  }
};
