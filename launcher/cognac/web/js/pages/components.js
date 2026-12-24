import {t as localText} from "../i18n.js";
import {switches} from "../cognac.js";

export default {
  id: "components", title: localText("Components"), icon: "package", order: 15,
  async mount(el, ctx) {
    const {api,ui,signal}=ctx,{h,button}=ui;
    const host=h("div",{class:"package-list"}),message=h("span",{role:"status"});
    const progress=h("progress",{max:1,hidden:true,"aria-label":localText("Installation of components")});
    const status=h("div",{class:"package-status",hidden:true},message,progress);
    const extra=h("div"),checked=h("small",{"aria-live":"polite"});
    const opened=new Set();
    const nvidia=h("div",{class:"component-nvidia"});
    let updateControls;
    async function refreshControls(){
      if(updateControls)await updateControls();
      else updateControls=await switches(nvidia,ctx,["reflex"],true);
    }
    let watching=null,data,working=false,adapterAttempt=0,adapterTimer;
    const more=h("section",{class:"ve-panel model-list"},
      h("div",{class:"ve-head"},h("strong",{},localText("Additional modules")),checked),extra);
    const refresh=button({label:localText("Check it out"),icon:"refresh",size:"s",onClick:()=>load(true)});
    el.append(ui.pageHeader({title:localText("Components"),actions:[
      refresh,button({label:localText("Downloads"),icon:"download",size:"s",onClick:()=>ctx.go("transfers")})]}),status,host);

    function lock(yes){
      working=yes;
      host.inert=more.inert=yes;
      refresh.disabled=yes;
      host.setAttribute("aria-busy",String(yes));
    }
    function tell(text,error=false){
      status.hidden=!text;
      message.textContent=text;
      status.classList.toggle("attention",error);
    }
    async function load(fresh=false){
      if(!host.firstChild)host.append(ui.skeleton({height:"14rem"}));
      const result=await api.get("/api/components/list",{fresh:fresh?1:0},{signal});
      if(signal.aborted)return;
      draw(result);
      if(result.root)await Promise.all([refreshControls(),loadExtra(fresh)]);
      if(result.setup_job&&!watching)watch(result.setup_job).catch(ui.report);
      else if(fresh&&!working)tell(localText("Checked in ")+new Date().toLocaleTimeString(document.documentElement.lang || "en"));
    }
    async function watch(job,inline){
      if(watching)return;
      watching=job;lock(true);
      try{
        const result=await ctx.trackJob(job,row=>{
          if(signal.aborted||row.state!=="running")return;
          tell(row.text||localText("Preparation of packages…"));
          if(inline)inline.textContent=row.text||localText("Preparation of packages…");
          if(row.total){progress.hidden=false;progress.value=(row.done||0)/row.total;}
        });
        if(signal.aborted)return;
        if(result.state!=="done"){
          const error=result.error||localText("Installation cancelled.");
          tell(error,true);
          if(inline){inline.textContent=error;inline.classList.add("warn");}
          ctx.toast(error,"bad");
        }else{
          const r=result.result||{},n=(r.installed?.length||0)+(r.imported?.length||0),saved=r.cached?.length||0;
          const text=[n?localText("Established · ")+n:"",saved?localText("To the library · ")+saved:""].filter(Boolean).join("    /    ")||localText("All files are already checked");
          const ready=r.enabled?(r.enabled==="neural"?"DLSS 5":"Frame Warp")+localText(" · switched on for the next launch"):text;
          tell(ready);
          if(inline)inline.textContent=ready;
          ctx.toast(ready,"ok");
        }
        await load();
        await ctx.refresh();
        return result.state==="done";
      }finally{progress.hidden=true;watching=null;lock(false);}
    }
    async function install(id,row){
      if(working)return;
      const repair=Boolean(row?.changed.length);
      if(repair&&!await ui.confirm({title:localText("Restore ")+row.title+"?",text:localText("Current files will be saved in backup. Launcher will install a verified version."),items:row.changed,confirmLabel:localText("Restore")}))return;
      lock(true);tell(localText("Checking local files and cache…"));
      try{
        const {job}=await api.post("/api/components/setup",{id,root:data.root,repair});
        return await watch(job);
      }catch(e){tell(e.message,true);throw e;}
      finally{lock(false);}
    }
    async function changeMode(row,opt,enabled){
      if(working)throw new Error(localText("Wait until the installation is complete."));
      const root=data.root;
      const bundle=opt.bundle&&data.items.find(x=>x.id===opt.bundle);
      if(enabled&&(!row.ok||(bundle&&!bundle.ok))){
        const target=bundle&&!bundle.ok?bundle:row;
        if(!await install(target.id,target))throw new Error(localText("Failed to identify component."));
        if(signal.aborted||root!==data.root)throw new Error(localText("The assembly has changed."));
      }
      lock(true);
      try{
        const result=await api.post("/api/components/toggle",{id:row.id,control:opt.key,enabled,root:data.root});
        if(signal.aborted)return;
        draw(result);
        await Promise.all([refreshControls(),loadExtra()]);
        const tag=row.id+"-"+opt.key;
        host.querySelector('[data-switch="'+tag+'"] button')?.focus({preventScroll:true});
        const extra=opt.bundle?enabled?localText(" For RTX 30 power-up 2× s MFG-Unlocker."):localText(" Generation and MFG-Unlocker switched off."):
          opt.key==="upscaler"&&!enabled?localText(" Frame generation is also off."):"";
        tell(localText("Settings saved for the next launch.")+extra);
        await ctx.refresh();
      }catch(e){tell(e.message,true);throw e;}
      finally{lock(false);}
    }
    async function startup(enabled){
      await api.post("/api/components/setup",{id:"auto",root:data.root,enabled});
      data.auto=enabled;
      tell(enabled?localText("At launch, the launcher will install the missing files of the selected profile."):localText("Autoinstallation of required files is turned off."));
    }
    function open(id){return api.post("/api/components/open",{id});}
    function draw(next){
      data=next;
      const {root,items,catalog,backup}=data;
      if(!root){
        host.replaceChildren(ui.banner({kind:"info",title:localText("Select assembly Cognac"),
          text:localText("Specify the folder with cognac-runtime.json in the settings or place the assembly in runtime near-launcher."),
          actions:button({label:localText("Choose build"),onClick:()=>ctx.go("settings")})}),
          h("section",{class:"ve-panel"},catalog.map(item=>h("div",{class:"ve-row"},
            h("div",{class:"ve-copy"},h("strong",{},item.title),h("small",{},item.description))))));
        return;
      }
      const disabled=!ctx.state().app.can_run||ctx.state().app.isolated;
      const unavailable=disabled||!data.queued;
      const supported=items.filter(x=>x.compatible);
      const optional=items.filter(x=>!x.compatible);
      const need=supported.filter(x=>!x.ok&&!x.changed.length);
      const ready=supported.filter(x=>x.ok).length;

      const titles=Object.fromEntries(items.map(x=>[x.id,x.title]));
      const quick=(label,icon,onClick)=>button({size:"s",label,icon,onClick});
      const setup=h("section",{class:"ve-panel package-setup"},
        h("div",{class:"ve-head"},
          h("div",{class:"ve-copy"},h("strong",{},localText("Ready for assembly · ")+ready+localText(" of ")+supported.length),
            h("small",{},localText("Including modules for your graphics card, other packages are saved to the library."))),
          button({label:localText("Set it all up"),kind:"primary",size:"s",icon:"download",
            disabled:unavailable,onClick:()=>install("all")})),
        h("div",{class:"setup-options"},
          ui.toggle({label:localText("Autoinstallation of required files"),checked:data.auto,disabled:unavailable,onChange:startup}),
          need.length?button({label:localText("Only for assembly"),size:"s",kind:"ghost",disabled:unavailable,onClick:()=>install("compatible")}):null,
          button({label:"folder",kind:"ghost",icon:"folder",size:"s",onClick:()=>open("")})));
      if(unavailable)setup.append(h("p",{class:"muted"},disabled?localText("Viewing without installing and changing settings."):localText("Restart the launcher to start the queue.")));
      function line(x){
        const changed=Boolean(x.changed.length),inLibrary=!x.compatible&&!x.ok&&x.library&&!changed;
        const state=changed?localText("Changed"):x.ok?x.compatible?localText("Established"):localText("It’s in the file"):inLibrary?localText("In the library"):x.cached?localText("In cash"):x.compatible?localText("Absent"):localText("Outside assembly");
        const label=changed&&x.compatible?localText("Restore"):x.ok?localText("Reinstall"):x.compatible?localText("Install"):localText("To the library");
        const title=x.compatible?localText("Prepare and install ")+x.title:localText("Install in a separate library without connecting to the current assembly");
        const controls=h("div",{class:"package-actions"});
        const action=()=>button({size:"s",kind:x.ok?"secondary":x.compatible?"primary":"secondary",icon:x.ok?"refresh":"download",
          label,ariaLabel:label+" · "+x.title,disabled:unavailable,title,onClick:()=>{
            const target=(!changed&&!x.ok&&x.switches[0]?.bundle&&items.find(y=>y.id===x.switches[0].bundle&&!y.ok))||x;
            return install(target.id,target);
          }});
        if(inLibrary)controls.append(quick("folder","folder",()=>api.post("/api/components/library",{id:x.id})));
        else if(!x.ok&&(x.compatible||!changed))controls.append(action());
        if(x.compatible&&!x.switches.length&&x.ok)controls.append(h("small",{class:"muted"},x.id==="mfg"?data.items.find(i=>i.id==="sl")?.switches[0]?.on?localText("On"):localText("Off"):x.required?localText("Mandatory"):localText("Automatically")));
        if(x.compatible)for(const opt of x.switches){
          const sw=ui.toggle({checked:opt.on,disabled:disabled||(!opt.on&&(!!opt.blocked||(!x.ok&&(unavailable||changed)))),ariaLabel:x.title+" · "+opt.label,onChange:on=>changeMode(x,opt,on)});
          const hint=opt.blocked||(!x.ok?localText("When switched on, the component will be installed automatically."):opt.key==="frames"?localText("FSR 2×. If scaling is turned off, it will turn on FSR."):opt.key==="upscaler"?localText("Turning on changes the scaling method. Turning off will turn off human resource generation."):opt.label);
          controls.append(h("label",{class:"component-switch","data-switch":x.id+"-"+opt.key,title:hint},
            h("span",{},opt.key==="frames"?localText("Generation 2×"):x.switches.length>1?localText("Scope"):opt.on?localText("On"):localText("Off")),sw));
        }
        const detail=h("div",{class:"package-detail selectable",id:"details-"+x.id,hidden:!opened.has(x.id)},
          h("p",{},x.description),
          !x.compatible?h("p",{},localText("There is no feature support in this build.The launcher will not load this module when the game is launched.")):null,
          h("p",{},localText("Catalog version · ")+x.version+localText("   /   On disk · ")+(x.size||x.library_size?ctx.fmt.bytes(x.size||x.library_size):"—")+
            (x.updated||x.library_updated?"   /   "+new Date((x.updated||x.library_updated)*1000).toLocaleDateString():"")),
          h("p",{},localText("Dependencies · ")+(x.dependencies.map(k=>titles[k]).join(", ")||"no")+localText("   /   Signed · ")+(x.signers.join(", ")||(x.invalid.length?"invalid":localText("no data")))),
          h("p",{},x.url),x.missing.length&&x.compatible?h("p",{},localText("Absent · ")+x.missing.join(", ")):null,
          changed?h("p",{class:"attention"},localText("Auto replacement missed · ")+x.changed.join(", ")):null,
          h("div",{class:"ve-actions"},x.ok&&x.compatible?action():null,
            x.size?quick("folder","folder",()=>open(x.id)):null,
            x.compatible&&x.switches.length?quick("Graphics","sliders",()=>ctx.go("graphics",["upscaler"])):null));
        const expand=h("button",{type:"button",class:"package-chevron","aria-expanded":String(!detail.hidden),
          "aria-controls":detail.id,"aria-label":localText("Details · ")+x.title,onclick:()=>{
            detail.hidden=!detail.hidden;
            if(detail.hidden)opened.delete(x.id);else opened.add(x.id);
            expand.setAttribute("aria-expanded",String(!detail.hidden));
          }},ctx.icon("chevron-down"));
        const name=h("button",{type:"button",class:"package-name",onclick:()=>expand.click()},
          ctx.icon("package"),h("span",{class:"ve-copy"},h("strong",{},x.title),
            h("small",{},(x.switches[0]?.blocked||x.usage)+(x.size||x.library_size?" · "+ctx.fmt.bytes(x.size||x.library_size):"")),
            x.id==="sl"&&x.switches[0]?.on?h("small",{class:x.presented===false?"attention":""},
              x.presented===true?localText("Last launch Streamline extra-frame."):
              x.presented===false?localText("Last launch Streamline No additional staffing was provided."):localText("There’s no confirmation of the footage’s withdrawal.")):null));
        return h("div",{class:"package-row","data-component":x.id},
          h("div",{class:"package-main"},name,h("span",{class:"ve-flag "+(changed?"warn":x.ok&&x.compatible?"":"note")},state),
            controls,expand),detail);
      }
      const inactive=h("details",{class:"extras package-inactive"},
        h("summary",{},localText("Other components · ")+optional.length),optional.map(line));
      inactive.open=opened.has("inactive");
      inactive.ontoggle=()=>{if(inactive.isConnected){if(inactive.open)opened.add("inactive");else opened.delete("inactive");}};
      host.replaceChildren(setup,
        supported.some(x=>x.switches.length)?h("section",{class:"ve-panel"},h("div",{class:"ve-head"},h("strong",{},localText("Graphics")),
          h("small",{},localText("Apply at the next start of the game"))),supported.filter(x=>x.switches.length).map(line)):h("div"),
        nvidia,more,
        h("section",{class:"ve-panel"},h("div",{class:"ve-head"},h("strong",{},localText("Libraries"))),
          supported.filter(x=>!x.switches.length).map(line),optional.length?inactive:null));
      if(backup)host.append(button({label:localText("Roll back the installation"),title:backup.keys.map(k=>titles[k]||k).join(", "),icon:"undo",disabled,
        onClick:async()=>{if(await ui.confirm({title:localText("Return previous files?"),text:localText("Current versions will remain in backup. Autoinstall can return missing libraries at the next start."),confirmLabel:localText("Return")})){
          await api.post("/api/components/rollback",{name:backup.name});await load(true);await ctx.refresh();
        }}}));
    }

    // The setup job can also enable the model after rechecking the active adapter.
    const told={frame_warp:h("small",{"aria-live":"polite"}),neural:h("small",{"aria-live":"polite"})};
    const flag=(state,text)=>h("span",{class:"ve-flag "+(state==="ok"?"":state==="warn"?"warn":"note")},text);
    const line=(label,text,...tail)=>h("div",{class:"ve-row"},h("div",{class:"ve-copy"},h("strong",label),h("small",text)),tail);
    const fact=c=>line(c.label,c.text,flag(c.state,{ok:localText("It fits"),warn:localText("Check it out")}[c.state]||"info"));
    function say(card,text,bad){told[card].textContent=text;told[card].classList.toggle("warn",Boolean(bad));}
    async function loadExtra(again){
      if(!extra.firstChild)extra.replaceChildren(ui.skeleton({height:"14rem"}));
      const result=await api.get("/api/components/experimental",again?{refresh:1}:null,{signal:ctx.signal});
      if(signal.aborted||result.root!==data.root)return;
      drawExtra(result);
      clearTimeout(adapterTimer);
      if(!result.neural.current && adapterAttempt++ < 4){
        adapterTimer=setTimeout(()=>{
          if(!signal.aborted&&!working)load().catch(ui.report);
        },1200);
      }
      if(again){say("frame_warp","");say("neural","");checked.textContent=localText("Checked in ")+new Date().toLocaleTimeString(document.documentElement.lang || "en");}
    }
    async function apply(name,file,action,enabled=false){
      if(working)return;
      const root=data.root;
      if(enabled&&name==="frame_warp"&&data.items.some(x=>x.switches?.some(s=>s.on&&["frames","dlss_fg"].includes(s.key)))&&
        !await ui.confirm({title:localText("Turn it on Frame Warp?"),text:localText("City It’s going to shut down human resource generation. These modes can’t be used together."),confirmLabel:localText("Turn it on")})){await load();return;}
      if(action==="repair"&&!await ui.confirm({title:localText("Restore the module?"),text:localText("The current file will be saved in the backup."),items:[file.path],confirmLabel:localText("Restore")}))return;
      if(action==="delete"&&!await ui.confirm({title:localText("Remove the module?"),text:localText("The file will move to the backup of the build."),items:[file.path],danger:true,confirmLabel:localText("Put it away")}))return;
      try{
        if(action==="auto"||action==="repair"){
          lock(true);
          say(name,localText("File verification and download preparation…"));
          const {job}=await api.post("/api/components/setup",{root,id:file.id,repair:action==="repair",enable:enabled});
          await watch(job,told[name]);
          return;
        }
        if(enabled){
          const dlss=data.items.find(x=>x.id==="dlss");
          if(!dlss?.ok&&(!dlss||!await install("dlss",dlss)))return;
        }
        if(signal.aborted||root!==data.root)return;
        lock(true);
        if(action==="delete"){
          await api.post("/api/components/remove",{root,id:file.id,confirm:true});
          say(name,localText("File moved to backup."));
        }else if(action!=="toggle"){
          say(name,localText("Select the library in the open window."));
          const r=await api.post("/api/components/import",{root,id:file.id});
          if(r.cancelled){say(name,"");return;}
          say(name,localText("File installed and verified."));
        }
        if(action==="toggle"||enabled){
          await api.post("/api/components/toggle",{root,id:file.id,control:name,enabled});
          say(name,enabled?localText("Included for the next launch with DLSS."):localText("It’s off. The library is saved."));
        }
        if(!signal.aborted){await load();await ctx.refresh();}
      }catch(e){
        if(!signal.aborted){say(name,e.message,true);await load();throw e;}
      }finally{lock(false);}
    }
    function drawExtra(result){
      const {pc,root}=result,{settings}=data;
      const disabled=!root||!ctx.state().app.can_run||ctx.state().app.isolated;
      function model(name){
        const card=result[name],warp=name==="frame_warp";
        const file=card.files.find(f=>f.mine)||card.files[0];
        const on=settings[name]==="1",suitable=card.declared&&(warp?file.mine:card.backend===file.id);
        const missing=file.state==="missing"&&!card.ready;
        const action=(f,label,mode,enable=false)=>button({size:"s",label,
          ariaLabel:label+" · "+f.title,icon:mode==="auto"?"download":mode==="delete"?"undo":"folder",
          disabled:disabled||(mode==="delete"&&on),kind:enable?"primary":"secondary",
          onClick:()=>apply(name,f,mode,enable)});
        const hint=!card.declared?localText("This build allows you to install the file. It requires engine support to enable it."):
          !suitable?localText("There is no compatible model for the selected graphics card."):
          missing?(warp?localText("NVIDIA 310.7 · non-staffing"):file.id==="nr-compat"?localText("RTX 30 / 40 · openNR · experiment"):"RTX 50 · NVIDIA 310.9.16.0")+
            " · "+(file.download_size/1048576).toLocaleString(document.documentElement.lang || "en",{maximumFractionDigits:1})+localText(" MB"):
          card.ready?(on?localText("Selected for the next launch"):localText("Inclusion will select scaling DLSS.")):
          card.checks.find(x=>x.state==="warn")?.text||card.state_text;
        const moreInfo=h("details",{class:"extras model-details"},h("summary",{},localText("Verification and files")),
          card.files.map(f=>h("div",{class:"ve-row ve-component"},
            h("div",{class:"ve-copy"},h("strong",{},f.title),h("small",{},f.description),
              h("small",{class:"mono selectable"},f.spec),f.why?h("small",{class:"ve-missing"},f.why):null,
              f.lines.map(x=>h("small",{},x)),h("small",{},f.note)),
            h("div",{class:"ve-actions"},
              f.state==="missing"?action(f,localText("Auto-installer"),"auto"):f.state==="changed"?action(f,localText("Restore"),"repair"):null,
              action(f,f.state==="missing"?localText("My file"):localText("Replace"),"manual"),
              ["ok","changed"].includes(f.state)?action(f,localText("Put it away"),"delete"):null))),
          card.checks.map(fact),warp?line(localText("Source"),card.credit):ui.table({dense:true,caption:localText("Compatibility DLSS 5"),rows:card.matrix,
            columns:[{key:"label",label:localText("Video card"),render:r=>r.label+(r.current?localText(" · This PC"):"")},
              {key:"backend_text",label:localText("Module")},{key:"driver",label:localText("Driver")},{key:"state_text",label:localText("Verification")}]}));
        moreInfo.open=opened.has(name);
        moreInfo.ontoggle=()=>{if(moreInfo.isConnected){if(moreInfo.open)opened.add(name);else opened.delete(name);}};
        const sw=ui.toggle({checked:on,ariaLabel:card.title+localText(" · On / Off"),disabled:disabled||!card.declared||
          (!on&&(!suitable||(!missing&&!card.ready))),onChange:v=>apply(name,file,v&&missing?"auto":"toggle",v)});
        return h("div",{class:"model-card","data-model":name},
          h("div",{class:"package-main"},
            h("div",{class:"ve-copy model-copy"},h("strong",{},card.title),h("small",{},hint),told[name]),
            h("div",{class:"package-actions"},
              missing&&suitable?action(file,localText("Install and enable"),"auto",true):
                missing?flag("note",pc.adapter?localText("Unavailable"):localText("Checking the PC")) :
                file.state==="changed"?action(file,localText("Restore"),"repair",suitable):flag(card.ready?"ok":"note",card.ready?localText("Checked out"):file.state==="ok"?localText("Established"):localText("Check it out")),
              h("label",{class:"component-switch"},h("span",{},on?localText("On"):localText("Off")),sw))),moreInfo);
      }
      extra.replaceChildren(...[pc.fixture?line(localText("Hardware"),pc.fixture):null,model("neural"),model("frame_warp")].filter(Boolean));
      checked.textContent=pc.adapter||"";
    }
    await load();
  }
};
