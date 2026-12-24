import {t as localText} from "../i18n.js";
import {editEdition,editionLabel} from "../editions.js";

// Entry point for an idle launcher. Keep live counters separate from the readiness report.
export default {
  id:"home",
  async mount(el,ctx){
    el.classList.add("ce-overview");
    const {ui,icon,api,go,signal}=ctx,{h,button}=ui;
    const link=(label,id,rest=[])=>button({label,kind:"ghost",size:"s",iconRight:"chevron-right",onClick:()=>go(id,rest)});
    const head=(title,action)=>h("div",{class:"block-head"},h("h2",{},title),action);
    const hero=h("section",{class:"overview-hero"},ui.skeleton({height:"7rem"}));
    const checks=h("div",{class:"setup-list"}),profile=h("div",{class:"config-grid"});
    const gpu=h("span",{class:"gpu-title"});
    const meters=["CPU","GPU",localText("RAM"),"VRAM"].map(title=>{
      const value=h("strong",{},"—"),bar=h("i",{class:"dial","aria-hidden":"true"});
      return {node:h("div",{class:"meter"},bar,h("div",{},h("small",{},title),value)),
        set(n,tooltip){
          value.textContent=Number.isFinite(n)?Math.round(n)+" %":"—";
          value.title=tooltip||"";
          bar.style.setProperty("--used",Number.isFinite(n)?Math.min(100,Math.max(0,n))+"%":"0%");
        }};
    });
    function sample(s){
      if(!s)return;
      const ram=(n,t)=>Number.isFinite(n)&&t>0?n/t*100:null;
      meters[0].set(s.cpu_percent);
      meters[1].set(s.gpu_percent,s.gpu_why||"");
      meters[2].set(ram(s.ram_used_mb,s.ram_total_mb));
      meters[3].set(ram(s.vram_used_mb,s.vram_total_mb),s.gpu_why);
    }
    ctx.on("sample",sample);
    const editions=button({label:localText("Editions and bundles"),icon:"package",class:"edition-open",kind:"ghost",size:"s",onClick:openEdition});
    function showEdition(prefs){
      const label=editionLabel(prefs);
      editions.replaceChildren(icon("package"),h("span",{},label));
      editions.title=localText("Installation profiles · ")+label;
    }
    async function openEdition(){
      await editEdition(ctx,async prefs=>{showEdition(prefs);await load();});
    }
    const summary=h("div",{class:"ce-summary"});
    const launchBar=h("div",{class:"ce-launch"});
    el.append(h("div",{class:"ce-cover"},hero,launchBar),
      h("div",{class:"ce-dashboard"},
        h("section",{class:"block ce-setup"},head(localText("Launch checks"),link(localText("Diagnostics"),"health")),checks),
        h("section",{class:"block ce-config"},head(localText("Graphics settings"),link(localText("Configure"),"graphics")),summary,profile),
        h("section",{class:"block telemetry"},head(h("span",{},localText("System"),gpu),link(localText("Monitor"),"monitor")),
          h("div",{class:"meters"},meters.map(m=>m.node)))),
      h("div",{class:"quick-row"},editions,
        [["history",localText("Session history"),"home",["session"]],["target",localText("Tuning"),"tuning"],["layers",localText("Shaders"),"shaders"],["folder",localText("Folders"),"settings"]]
        .map(([ic,label,id,rest])=>button({label,icon:ic,kind:"ghost",size:"s",onClick:()=>go(id,rest)}))));
    async function pick(){
      if(ctx.state().app.isolated||!ctx.state().app.can_run)return go("settings");
      const ans=await api.post("/api/appearance/pick-folder",{what:"game_dir"});
      if(ans.chosen){await ctx.refresh();await load();}
    }
    async function launch(){
      const r=await api.post("/api/runner/play",{});
      if(!r.preview)return go("home",["session"]);
      await ui.modal({title:localText("Launch command"),body:h("p",{class:"selectable"},r.would_run.join(" ")),actions:[{label:localText("Close"),value:true}]}).open();
    }
    let pending=0;
    async function load(){
      const serial=++pending;
      const [f,lib]=await Promise.all(["runner/preflight","components/list"].map(id=>api.get(id,null,{signal})));
      if(signal.aborted||serial!==pending)return;
      const s=ctx.state(),rt=s.runtimes?.active,d=f.describe||{},run=s.runner||{};
      const needed=lib.items.filter(x=>x.required),good=needed.filter(x=>x.ok);
      const ok=rt?.status==="supported",game=f.game_exe_present,libs=good.length===needed.length;
      const busy=run.busy||run.running||run.other_game;
      const ready=ok&&game&&libs&&!f.refusal&&!f.describe_error;
      const [label,ic,action]=busy?[localText("Go to the session"),"activity",()=>go("home",["session"])]:
        !ok?[localText("Choose build"),"package",()=>go("settings")]:
        !game?[localText("Select game folder"),"folder-open",pick]:!libs?[localText("Check components"),"package",()=>go("components")]:
        !ready?[localText("Open diagnostics"),"shield",()=>go("health")]:
        [s.app.can_run?localText("Play"):localText("Show command"),"play",launch];
      const heading=rt?.adapter==="cognac-package"?"Cognac Engine":rt?.label||"Cognac Engine";
      const consoleLabel={"series-s":"Series S","series-x":"Series X","ps5-pro":"PS5 Pro"}[d.console_profile||d.console];
      const render=d.render?.join(" × "),output=d.output?.join(" × ");
      const modes={"0.42":localText("Max. FPS"),"0.5":localText("Performance"),"0.58":localText("Balanced"),"0.667":localText("Quality"),"1":d.upscaler==="dlss"?"DLAA":localText("Native")};
      const mode=modes[String(d.render_scale)] || (d.render_scale?Math.round(d.render_scale*100)+"%":localText("Auto"));
      const cells=[[localText("Console"),consoleLabel,"console"],[localText("Render"),render,"scale"],[localText("Output"),output,"output"],
        [localText("Upscaling"),d.upscaler&&d.upscaler!=="off"?d.upscaler.toUpperCase()+" · "+mode:mode,"upscaler"]];
      summary.hidden=!d.output;
      summary.replaceChildren(...cells.map(([key,val,target])=>h("button",{type:"button",onclick:()=>go("graphics",[target])},
        h("small",{},key),h("strong",{},val||localText("Auto")))));
      const status=busy?localText("Active session"):ready?localText("Ready to play"):!ok?localText("Select a build"):!game?localText("Select your game folder"):!libs?localText("Missing libraries"):localText("Check settings");
      hero.replaceChildren(h("div",{class:"mesh","aria-hidden":"true"}),
        h("div",{class:"hero-text"},
          h("div",{class:"build-line"},"CITY",h("i"),"WINDOWS",rt?.version?h("span",{},"v"+rt.version):null),
          h("h1",{},heading==="Cognac Engine"?["Cognac",h("em",{},"Engine")]:heading)));
      launchBar.replaceChildren(
        h("div",{class:"launch-status "+(busy||ready?"ready":"attention")},icon(busy?"activity":ready?"check-circle":"alert"),status),
        h("div",{class:"hero-actions"},button({label,icon:ic,kind:"primary",size:"l",onClick:action}),
          ui.iconButton({icon:"more",label:localText("Launch options"),kind:"secondary",size:"l",onClick:more})));
      async function more(){
        const answer=await ui.modal({title:localText("Launch options"),body:h("div",{class:"action-stack"},
          [[localText("Session and magazine"),"home","list"],[localText("Set up launch"),"settings","settings"],[localText("Secure launch"),"safe","shield"]].map(([label,id,ic])=>
            button({label,icon:ic,disabled:id==="safe"&&(!ready||Boolean(busy)||!lib.root),onClick:e=>{
              e.currentTarget.closest("dialog").close();if(id==="safe")return import("../cognac.js").then(m=>m.safeStart(api,ui));
              go(id,id==="home"?["session"]:[]);
            }}))),actions:[{label:localText("Close"),value:true}]}).open();
      }
      function line(title,value,pass,click){
        return h("button",{type:"button",class:"setup-row",onclick:()=>Promise.resolve(click()).catch(ui.report)},
          h("span",{class:pass?"pass":"attention"},icon(pass?"check-circle":"alert")),
          h("span",{},title),h("small",{title:value},value),icon("chevron-right"));
      }
      checks.replaceChildren(line(localText("Build"),rt?.version||rt?.status_text||localText("Unselected"),ok,()=>go("settings")),
        line(localText("Game files"),game?localText("Found"):localText("Choose folder"),game,pick),
        line(localText("Components"),needed.length?good.length+localText(" of ")+needed.length:localText("No data"),libs&&needed.length,()=>go("components")));
      const values=[d.profile_id==="cognac-console"||d.console_profile==="ps5-pro"?
          [localText("Window mode"),d.fullscreen?localText("Borderless"):localText("Windowed"),"mode"]:[localText("Detail"),d.profile_name?.replace(/^Cognac: /,""),"profile"],
        [localText("Filtering"),d.anisotropy,"af"],[localText("Frame generation"),d.frame_gen?d.frame_gen+"×":localText("Off"),"fg"],
        [localText("Frame limit"),d.fps_cap?d.fps_cap+" FPS":null,"cap"]];
      profile.replaceChildren(...values.map(([name,v,key])=>h("button",{type:"button",onclick:()=>go("graphics",[key])},h("small",{},name),h("strong",{},v||"—"))));
      gpu.textContent=f.facts?.gpus?.[0]?.name||"";
      sample(f.latest);
    }
    ctx.on("run",()=>ctx.refresh().then(load).catch(ui.report));
    const [,prefs]=await Promise.all([load(),api.get("/api/appearance/editions",null,{signal}).catch(()=>null)]);
    if(!signal.aborted&&prefs)showEdition(prefs);
    if(!signal.aborted&&ctx.route()[0]==="editions"){
      ctx.setRoute([]);
      openEdition().catch(ui.report);
    }
  }
};
