import {t as localText} from "./i18n.js";
// Cognac Launcher: the Cognac runtime package's own panels (the settings of cognac-settings.json, the PC check, the
// optional switches a runtime declares in cognac-features.json, the notices every page shows). They talk only to
// the launcher's own routes through ctx.api: /api/runtimes/cognac (settings), /api/runtimes/pc (the check and the one
// recommendation of backend/machine.py), /api/runtimes/notices (what must be said before and after a start).
const path = "/api/runtimes/cognac";
// A tab's own settings, then the optional switches of that group (backend/features.py OPTIONAL "group").
const groups = [
  [localText("Graphics"), ["console","upscaler","scale","preset","sharp","af"], "picture"],
  [localText("Display"), ["output","mode","hdr","tearing","vsync","cap","pacing"], null],
  [localText("Experimental features"), [], "experimental"],
  [localText("World"), [], "world"],
  [localText("Controls"), ["controls","prompts","triggers"], null],
  [localText("Game and paths"), ["intro","mods"], null],
  [localText("Advanced"), ["profile","menu_layout","mips","warm"], null]
];
export const labels = {
  menu_layout:[localText("F10 menu"), localText("Use Tab or Q and E to switch sections. Use the arrow keys to change values.")],
  profile:[localText("Graphics profile"), localText("Choose the base settings for lighting, shadows and reflections.")],
  console:[localText("Console profile"), localText("Series S favors performance. Series X increases detail. PS5 Pro adds more demanding shadows and effects.")],
  mode:[localText("Window mode"), localText("Choose between a borderless fullscreen window and a regular window.")],
  output:[localText("Resolution"), localText("Final image size after upscaling.")],
  hdr:["HDR10", localText("Enable HDR in Windows before turning this on.")],
  tearing:[localText("Allow tearing"), localText("Can reduce latency on variable refresh rate displays. Disable VSync to use this option.")],
  vsync:[localText("Vertical sync"), localText("Synchronize presentation with the display to prevent tearing.")],
  cap:[localText("Frame limit"), localText("Set the maximum frame rate. A 25 FPS target allows 40 ms per frame.")],
  pacing:[localText("Frame pacing"), localText("Avoid trying to catch up immediately after a slow frame.")],
  af:[localText("Texture filtering"), localText("Higher anisotropic filtering keeps angled surfaces such as roads and walls clearer.")],
  upscaler:[localText("Upscaler"), localText("DLSS and FSR reconstruct the image at the output resolution. When disabled, the game controls scaling.")],
  scale:[localText("Scaling mode"), localText("A higher internal resolution preserves more detail and increases GPU load.")],
  sharp:[localText("Sharpness"), localText("Excessive sharpening can cause shimmering in fine details.")],
  preset:[localText("DLSS model"), localText("The default DLSS preset is K.")],
  controls:[localText("Input device"), localText("Choose a keyboard and mouse or a controller.")],
  prompts:[localText("Button prompts"), localText("Select the button icons shown in the game.")],
  triggers:[localText("Adaptive triggers"), localText("Enable trigger effects on compatible DualSense controllers.")],
  mods:[localText("Mods"), localText("Load mods at startup. Press F4 to open the trainer if installed.")],
  intro:[localText("Intro video"), localText("Play the opening video at startup.")],
  mips:[localText("Texture cache, MiB"), localText("Limit memory used to retain texture mip levels.")],
  warm:[localText("Pipeline warmup"), localText("Reuse the list of previously encountered pipelines.")]
};
const pretty = {compact:localText("Right"),wide:localText("Wide"),"series-s":"Series S","series-x":"Series X","ps5-pro":"PS5 Pro","console":localText("By console profile"),"series-x-performance":"Series X Performance","1440p-balanced":"1440p Balanced","1440p-quality":"1440p Quality",street:localText("Town · 7 GiB"),metro:localText("Town · Metro"),"metro-plus":localText("Metro+ 2K - new schedule, to be checked"),
  clear:"City Clear",quality:localText("Quality"),balanced:localText("Balanced"),
  performance:localText("Performance"),stable25:localText("Stable 25 FPS"),city:localText("City (former)"),classic:localText("Classic (former)"),
  windowed:localText("Windowed"),borderless:localText("Borderless"),auto:localText("Auto"),mnk:"keyboard",pad:"gamepad",
  keys:localText("Keyboards"),xbox:"Xbox",playstation:"PlayStation",off:localText("Off"),dlss:"DLSS",fsr:"FSR","2x":"2×"};
// A size the script takes and no Cognac runtime has (backend/machine.py NEAREST_OUTPUT): offered no more; a settings
// file that holds it keeps it, with the words.
const gone = {output:{"1600x900":"1920 × 1080"}};
const field = (h,label,note,control,extra) => h("div",{class:"ve-row"},
  h("div",{class:"ve-copy"},h("strong",label),h("small",note),extra||null),control);
const valueName = (key,list,x) => list.join("")==="01"?(x==="1"?localText("On"):localText("Off")):pretty[x]||x;

/** One optional switch (a row of data.optional) as a settings row: disabled with its reason when the active runtime
 *  does not have it, each unavailable value with its own reason. */
function optionalRow(h,ui,row,values,save) {
  const value=values[row.key];
  const reasons=[];
  let off=!row.available, why=row.reason;
  if(row.with && values[row.with]!==undefined) {
    const parentOff=["0","off"].includes(values[row.with]);
    if(parentOff && row.available){off=true;why=localText("Available when the switch above is on.");}
  }
  let control;
  if(row.toggle) {
    const blocked=row.blocked||null;
    control=h("div",{class:"ve-segments"},[[row.off_value,localText("Off")],[row.on_value,localText("On")]].map(([x,name])=>h("button",{
      type:"button",disabled:(off&&!(x===row.off_value&&value===row.on_value))||(x===row.on_value&&Boolean(blocked)&&value!==x),title:x===row.on_value&&blocked?blocked:"",
      "aria-label":row.label+" · "+name,"aria-pressed":String(x===value),onclick:()=>save({[row.key]:x})},name)));
    if(blocked&&!off)reasons.push(blocked);
  } else if(row.key==="reflex") {
    control=h("div",{class:"ve-segments",role:"group","aria-label":row.label},row.values.map(v=>h("button",{
      type:"button",disabled:off||Boolean(v.reason),title:v.reason||v.label,
      "aria-label":"NVIDIA Reflex · "+v.label,"aria-pressed":String(value===v.value),onclick:()=>save({reflex:v.value})},
      v.value==="preset"?localText("Profile"):v.value==="boost"?"Boost":v.label)));
    const reason=row.values.find(v=>v.reason)?.reason;
    if(!off&&reason)reasons.push(reason);
  } else if(row.number) {
    control=ui.slider({min:row.number[0],max:row.number[1],step:0.1,value:Number(value),disabled:off,ariaLabel:row.label,
      format:v=>Number(v).toFixed(1).replace(".",",")+"°",onChange:v=>save({[row.key]:Number(v).toFixed(1)})});
  } else {
    control=h("select",{"aria-label":row.label,disabled:off,onchange:e=>save({[row.key]:e.target.value})},
      row.values.map(v=>h("option",{value:v.value,selected:v.value===value,disabled:Boolean(v.reason)&&v.value!==value,
        title:v.reason||""},v.label+(v.reason?localText(" — remotely"):""))));
    const seen=new Map();
    for(const v of row.values) if(v.reason){seen.set(v.reason,[...(seen.get(v.reason)||[]),v.label]);}
    if(!off)for(const [reason,names] of seen)reasons.push(names.join(", ")+": "+reason);
  }
  const extra=h("span",{},
    off&&why?h("small",{class:"ve-missing"},localText("Unavailable: ")+why):null,
    !off&&row.note?h("small",{class:"ve-missing"},row.note):null,
    reasons.map(text=>h("small",{class:"ve-missing"},text)),
    row.quick?null:h("small",{},localText("Changes from the next launch.")));
  return field(h,h("span",{},row.label,row.experimental?h("span",{class:"ve-tag"},localText("Experiment")):null),row.hint,control,extra);
}

/** The optional switches named by `keys`, drawn into `el` (the page localText("Tuning") shows frame generation, Frame
 *  Warp and Neural Rendering this way). Returns a function that draws them again from fresh data. */
export async function switches(el,ctx,keys,quick=false) {
  const {ui,api}=ctx,{h}=ui;
  let data=null;
  const draw=()=>{
    if(!data||!data.active){el.replaceChildren();return;}
    const rows=data.optional.filter(r=>keys.includes(r.key)&&(!quick||r.available||
      data.features.includes(({reflex:"reflex",neural:"neural-rendering",frame_warp:"frame-warp"})[r.key])));
    if(!rows.length){el.replaceChildren();return;}
    const section=h("section",{class:"ve-panel"},quick?h("div",{class:"ve-head"},h("strong",{},"NVIDIA"),
      h("small",{},localText("Saved for the next launch"))):null);
    for(const r of rows){
      const row=quick?{...r,quick:true,hint:r.key==="reflex"?localText("Boost Keeps the video card high frequency."):
        r.available?r.hint:""}:r;
      section.append(optionalRow(h,ui,row,data.values,async patch=>{
        section.inert=true;
        try{
          data=await api.post(path,patch);
          if(quick&&!ctx.signal.aborted)ctx.toast("Settings NVIDIA preserved","ok");
        }catch(e){ui.report(e);}
        finally{if(!ctx.signal.aborted)draw();}
      }));
    }
    section.inert=Boolean(quick&&(ctx.state().app.isolated||!ctx.state().app.can_run));
    el.replaceChildren(section);
  };
  const load=async()=>{data=await api.get(path,null,{signal:ctx.signal});draw();};
  await load();
  return load;
}

const AWAY="cognac.note-put-away";
const putAway=()=>{try{return localStorage.getItem(AWAY);}catch(e){return null;}};

/** What must be said before a start and after a run (a chosen upscaler whose library is missing or did not pass its
 *  check; a last run whose upscaler did not work; a start that failed with an experimental feature on), as banners
 *  in `el`. Used by the shell on every page and by the pages that want it in place. */
export async function notices(el,api,ui,go) {
  const {h}=ui;
  let data;
  try{data=await api.get("/api/runtimes/notices");}catch(e){return;}
  const items=[];
  for(const a of data.alerts||[]) {
    if(a.key&&putAway()===a.key)continue;       // a note the player has put away: it comes back for another file
    items.push(ui.banner({kind:{bad:"bad",info:"info"}[a.level]||"warn",title:a.when==="after"?localText("Last launch"):localText("Launch checks"),text:a.text,
      actions:a.action&&go?ui.button({label:a.action.label,size:"s",onClick:()=>go(a.action.page)}):null,
      onClose:a.key?()=>{try{localStorage.setItem(AWAY,a.key);}catch(e){/* told again next time */}}:null}));
  }
  const offer=data.safe_offer;
  if(offer) {
    items.push(ui.banner({kind:"warn",title:localText("Launch with experimental functions failed"),
      text:offer.text+localText(" A safe start will turn them off once; settings, caches and saves will not change."),
      actions:h("span",{},ui.button({label:localText("Secure launch"),kind:"primary",size:"s",onClick:()=>safeStart(api,ui)}))}));
  }
  el.replaceChildren(...items);
}

/** «Secure launch»: one start with the experimental features off (COGNAC_SAFE_MODE=1); nothing is written. */
export async function safeStart(api,ui) {
  if(!await ui.confirm({title:localText("Secure launch?"),text:localText("The game will run once without experimental features (Frame Warp, Neural Rendering, MFG-Unlocker, asynchronous compute, new lines of the picture, and instead of the profile Metro+ — s Metro. Saved settings, caches and saves will not change."),confirmLabel:localText("Play")}))return;
  const answer=await api.post("/api/runner/play",{safe:true});
  if(answer&&answer.preview)await ui.modal({title:localText("Viewing mode: Safe start command"),
    body:ui.h("pre",{class:"mono selectable"},(answer.would_run||[]).join(" ")),actions:[{label:localText("Close"),kind:"primary",value:true}]}).open();
}

export async function options(el,ctx) {
  const {ui,api}=ctx, {h}=ui;
  let data=await api.get(path,null,{signal:ctx.signal});
  if (!data.active) return false;
  let tab=0;
  const feedback=h("span",{class:"ve-flag","aria-live":"polite"},localText("Autosave"));
  const body=h("div"), tabs=h("div",{class:"ve-tabs"}), top=h("div");
  const advanced=()=>document.documentElement.dataset.mode==="full";
  const visible=r=>r.available||advanced()||(r.key==="neural"&&data.features?.includes("neural-rendering"));
  const shown=()=>groups.filter(([,,group])=>!group||["picture","frames"].includes(group)||data.optional.some(r=>r.group===group&&visible(r)));
  const history=async()=>{
    const {items}=await api.get("/api/runtimes/profiles",null,{signal:ctx.signal});
    const list=h("div",{class:"history-list"});
    const dialog=ui.modal({title:localText("History of settings"),body:list,actions:[{label:localText("Close"),value:true}]});
    if(!items.length)list.append(h("p",{},localText("The previous values will be saved after the first change.")));
    for(const item of items){
      const changes=Object.entries(item.diff).map(([k,v])=>(labels[k]?.[0]||data.optional.find(r=>r.key===k)?.label||k)+" · "+(pretty[data.values[k]]||data.values[k])+" → "+(pretty[v]||v));
      list.append(h("div",{class:"ve-row"},h("div",{class:"ve-copy"},h("strong",{},new Date(item.time*1000).toLocaleString("en-US")),
        changes.length?changes.map(line=>h("small",{},line)):h("small",{},localText("Current values"))),
        ui.button({label:localText("Return"),size:"s",disabled:!changes.length,onClick:async()=>{
          data=await api.post("/api/runtimes/profiles",{id:item.id,diff:item.diff});
          manual=false;undo=null;dialog.el.close();render();ctx.toast("Profile restored","ok");await ctx.refresh();
        }})));
    }
    await dialog.open();
  };
  // Rendering and console detail are separate. Neither action changes the display or enables FG.
  const modes=[
    [localText("Max. FPS"),"0.42","8x"],[localText("Performance"),"0.5","8x"],
    [localText("Balanced"),"0.58","16x"],[localText("Quality"),"0.667","16x"]
  ];
  const modeLabels={"0.42":localText("Max. FPS"),"0.5":localText("Performance"),"0.58":localText("Balanced"),"0.667":localText("Quality"),"0.75":localText("Ultra-quality")};
  const consoleMode=()=>data.choices.profile.includes("console");
  const matchMode=()=>modes.findIndex(([,scale,af])=>data.values.upscaler!=="off" &&
    data.values.scale===scale && data.values.af===af && data.values.profile===(consoleMode()?"console":({"0.42":"performance","0.5":"performance","0.58":"balanced","0.667":"quality"})[scale]));
  const renderSize=()=>data.values.upscaler==="off"?localText("Choosing a game"):data.values.output.split("x")
    .map(x=>Math.min(Math.floor(+x/16),Math.max(1,Math.round(+x*Number(data.values.scale)/16)))*16).join(" × ");
  const profileBar=h("div",{class:"ce-modes","aria-label":localText("Image quality"),role:"group"});
  const title=h("h2",{},localText("Graphics Studio")), subtitle=h("small");
  const hero=h("div",{class:"ce-lead"},title,subtitle);
  const headline=h("strong"), resolution=h("small");
  const advice=h("section",{class:"ce-advice"}), memory=h("details",{class:"ce-memory"});
  const undoBtn=h("button",{type:"button",class:"ce-text",disabled:true,onclick:async()=>{
    if(undo)await save(undo,true);
  }},localText("Undo"));
  const changes=h("button",{type:"button",class:"ce-changes",onclick:showChanges});
  let focusKey="console", manual=false, undo=null;
  const initial={...data.values};
  const changed=()=>Object.keys(initial).filter(k=>initial[k]!==data.values[k]);
  const printValue=(k,v)=>data.optional.find(r=>r.key===k)?.values?.find(o=>o.value===v)?.label ||
    valueName(k,data.choices[k]||[],v);
  const labelFor=k=>labels[k]?.[0]||data.optional.find(r=>r.key===k)?.label||k;
  async function showChanges(){
    const keys=changed();
    if(!keys.length)return;
    const lines=h("div",{class:"ce-diff"},keys.map(k=>h("div",{},h("strong",{},labelFor(k)),
      h("span",{},printValue(k,initial[k])+" → "+printValue(k,data.values[k])))));
    const result=await ui.modal({title:localText("Changes to the opening of the page"),body:lines,
      actions:[{label:localText("Close"),value:false},{label:localText("Return the original"),value:true}]}).open();
    if(result===true)await save(Object.fromEntries(keys.map(k=>[k,initial[k]])));
  }
  let linked=true;
  const kits={
    "series-s":["1920x1080","0.667","1080p · 67%"],
    "series-x":["2560x1440","0.667","1440p · 67%"],
    "ps5-pro":["2560x1440","1","1440p · 100%"]
  };
  const profiles={
    "series-s":["Series S",localText("Light"),localText("Lower"),localText("Reduces graphics workload and video memory use."),1,"#7de0cb"],
    "series-x":["Series X",localText("Detailed"),localText("Moderate"),localText("Increases the detail of the environment compared to Series S. Heavy scenes require more resources."),2,"#90bfff"],
    "ps5-pro":["PS5 Pro",localText("Maximum"),localText("12 GB recommended"),localText("Improves shadows, geometry and effects over Series X. The most demanding profile."),3,"#f1c38c"]
  };
  const profileInfo=()=>profiles[data.values.console]||[data.values.console,localText("Custom"),localText("Varies by scene"),"",0,"var(--sea)"];
  const live=h("div",{class:"ce-live","aria-live":"polite"});
  const steps=[1,2,3].map(()=>h("i"));
  const detail=h("section",{class:"ce-detail"},live,h("div",{class:"ce-level","aria-hidden":"true"},steps));
  let previousChoice="";
  function reveal(node){
    if(document.documentElement.dataset.motion==="off"||matchMedia("(prefers-reduced-motion: reduce)").matches)return;
    node.getAnimations().forEach(a=>a.cancel());
    node.animate([{opacity:.35,transform:"translateY(6px)"},{opacity:1,transform:"translateY(0)"}],{duration:260,easing:"ease-out"});
  }
  function drawPresets(){
    const v=data.values,m=data.graphics_memory||{};
    const index=manual?-1:matchMode();
    const model=(m.name||"").replace(/^(NVIDIA\s+)?GeForce\s+/i,"").replace(/^AMD\s+/i,"");
    const need=m.baseline_gb,gb=m.vram_gb||m.vram_mb/1024;
    const selected=index<0?localText("Custom"):modes[index][0];
    const heavy=v.console==="ps5-pro"&&gb<11.5;
    headline.textContent=selected;
    resolution.textContent=renderSize();
    const fit=heavy?localText("12 GB recommended for PS5 Pro"):gb&&need&&gb<need?localText("Check available VRAM"):
      v.console==="ps5-pro"?localText("High GPU load"):index<0?localText("Manual settings"):gb&&need?localText("Enough VRAM for this resolution"):localText("Graphics mode");
    subtitle.textContent=[model,fit].filter(Boolean).join("  ·  ");
    undoBtn.disabled=!undo;
    changes.disabled=!changed().length;
    changes.textContent=localText("Changes (")+changed().length+")";
    profileBar.replaceChildren(...[...modes,[localText("Custom")]].map(([name,scale,af],i)=>{
      const profile=consoleMode()?"console":["performance","performance","balanced","quality"][i];
      const own=i===4;
      const blocked=!own&&(!data.choices.scale.includes(scale)||!data.choices.profile.includes(profile));
      return h("button",{type:"button",disabled:blocked,"aria-pressed":String(own?index<0:index===i),
        title:own?localText("Open manual zoom and filtering settings"):name+" · "+Math.round(Number(scale)*100)+"% · "+af,
        onclick:()=>{
          tab=0;focusKey="scale";
          if(own){
            manual=true;render();
            body.querySelector('[data-param="scale"] select')?.focus({preventScroll:true});return;
          }
          if(!data.preset_scaler)return ctx.toast("Install DLSS or FSR in Components.","warn");
          manual=false;
          return save({profile,scale,af,upscaler:data.preset_scaler,console:v.console});
        },"aria-label":name},h("i",{"aria-hidden":"true"}),h("b",{},own?localText("Manual"):name===localText("Performance")?localText("Speed"):name),
          h("small",{},own?localText("Custom"):Math.round(+scale*100)+" %"));
    }));
    const fmt=x=>Number(x).toLocaleString("en-US",{maximumFractionDigits:1,minimumFractionDigits:1});
    const low=m.last_low_mb, high=m.last_high_mb, budget=m.budget_mb;
    const range=high&&budget;
    const [consoleName,detailName,,,tier,tint]=profileInfo();
    const signature=[v.console,selected,renderSize(),v.upscaler,v.af,v.profile].join("|");
    if(signature!==previousChoice){
      detail.style.setProperty("--profile-tone",tint);
      live.replaceChildren(h("small",{},localText("DETAIL LEVEL")),h("strong",{},consoleName),
        h("span",{},detailName+" · "+selected),
        h("span",{},localText("Render ")+renderSize()),h("span",{},localText("Output ")+v.output.replace("x"," × ")));
      steps.forEach((step,i)=>step.classList.toggle("active",i<tier));
      if(previousChoice)reveal(live);
      previousChoice=signature;
    }
    const target=v.console==="ps5-pro"?Math.max(12,need||0):need;
    const percent=gb&&target?Math.round(target/gb*100):0;
    memory.replaceChildren(h("summary",{},
      h("div",{class:"ce-gauge",style:{"--used":Math.min(100,percent)+"%","--sea":tint}},
        h("b",{},percent?percent+"%":"—")),
      h("div",{class:"ce-capacity"},h("small",{},localText("VRAM · GUIDE")),
        h("strong",{},target?fmt(target)+localText(" GiB"):localText("No estimate")),
        h("span",{},gb?localText("Capacity ")+fmt(gb)+localText(" GiB"):localText("Unknown capacity"))),ui.icon("chevron-down")),
      h("p",{},localText("Estimated VRAM for the selected output resolution. PS5 Pro is recommended for cards with 12 GiB or more. The ring shows the estimate as a share of your GPU memory.")),
      h("p",{},range?localText("Last launch: ")+fmt(low/1024)+"–"+fmt(high/1024)+localText(" GiB. DXGI budget ")+fmt(budget/1024)+localText(" GiB."):localText("No DXGI readings available.")));
    reveal(memory);
  }
  const impact={
    console:[localText("Depends on the profile"),localText("Geometry and effects")],scale:[localText("High"),localText("Render buffers")],
    output:[localText("High"),localText("Output buffers")],upscaler:[localText("High"),localText("Depends on the regime")],
    af:[localText("Low"),localText("A small expense")],sharp:[localText("Low"),localText("Sharp buffer")],
    mips:[localText("Varies by scene"),localText("Texture cache")],reflex:[localText("Input latency"),localText("A small expense")],
    fg:[localText("Output frequency"),localText("Supplemental buffers")],neural:[localText("High"),localText("Model and buffers")],
    texture_detail:[localText("Varies by scene"),localText("Textures")]
  };
  function showHelp(k){
    const changedKey=focusKey!==k;
    focusKey=k;
    const v=data.values,opt=data.optional.find(r=>r.key===k);
    const note=labels[k]?.[1]||opt?.hint||opt?.note||"";
    const pair=(a,b)=>h("div",{class:"ce-pair"},h("span",{},a),h("b",{},b));
    const load=impact[k];
    const [consoleName,,memoryHint,description]=profileInfo();
    const isConsole=k==="console";
    advice.replaceChildren(h("small",{},isConsole?localText("CONSOLE PROFILE"):localText("SETTING")),
      h("h3",{},isConsole?consoleName:labelFor(k)),h("p",{},isConsole?description:note),
      load?pair(localText("Impact on FPS"),k==="console"?({"series-s":localText("Lower"),"series-x":localText("Moderate"),"ps5-pro":localText("High")})[v.console]:load[0]):null,
      load?pair("VRAM",isConsole?memoryHint:load[1]):null,
      h("hr"),pair(localText("Render"),renderSize()),pair(localText("Output"),v.output.replace("x"," × ")));
    if(changedKey||isConsole)reveal(advice);
  }
  function wireHelp(row,key){
    row.dataset.param=key;
    const activate=()=>{if(focusKey!==key)showHelp(key);};
    row.addEventListener("mouseenter",activate);
    row.addEventListener("focusin",activate);
    row.addEventListener("pointerdown",activate);
    return row;
  }
  function choice(key,name,list,disabled){
    const text=x=>key==="scale"?(x==="1"?(data.values.upscaler==="dlss"?"DLAA":localText("Native")):modeLabels[x]||localText("Scope"))+" · "+Math.round(+x*100)+"%":valueName(key,list,x);
    const change=x=>{
      if(key==="scale")manual=true;
      return save({[key]:x,...(key==="scale"&&consoleMode()&&data.native_series_x?{profile:"console"}:{})});
    };
    return h("div",{class:"ce-choice"},
      h("select",{"aria-label":name,disabled,onchange:e=>change(e.target.value)},
        list.map(x=>h("option",{value:x,selected:x===data.values[key]},text(x)))),ui.icon("chevron-down"));
  }
  const onTab=(r,group)=>r.group===group||(group==="picture"&&r.group==="frames");
  // «Reset the tab»: only what differs, said before anything is written (it used to write 1920x1080 at once).
  const reset=async()=>{
    const [name,keys,group]=shown()[tab];
    const all=[...keys,...data.optional.filter(r=>onTab(r,group)&&r.available).map(r=>r.key)];
    if(group==="picture"&&consoleMode())all.push("profile");
    const patch=Object.fromEntries(all.filter(k=>data.values[k]!==data.defaults[k]&&data.choices[k].includes(data.defaults[k])).map(k=>[k,data.defaults[k]]));
    const names=Object.entries(patch).map(([k,v])=>{
      const row=data.optional.find(r=>r.key===k);
      const text=x=>row?(row.values.find(o=>o.value===x)||{label:x}).label:valueName(k,data.choices[k],x);
      return (row?row.label:labels[k][0])+": "+text(data.values[k])+" → "+text(v);});
    if(!names.length){ctx.toast("Everything is default on this tab.","info");return;}
    if(await ui.confirm({title:localText("Reset the tab «")+name+"»?",text:localText("These values will go back to default values. The other tabs will not change."),items:names,confirmLabel:localText("Drop it")}))await save(patch);
  };
  const side=h("aside",{class:"ce-side"},detail,memory,advice,changes,
    h("button",{type:"button",class:"ce-text",onclick:reset},localText("Reset section")));
  body.className="ce-options";
  const wrapper=h("section",{class:"ve-panel profile-editor ce-studio"},
    h("div",{class:"ce-top"},hero,undoBtn,feedback,ui.button({label:localText("History"),icon:"history",size:"s",onClick:history})),
    top,tabs,h("div",{class:"ce-split"},body,side));
  el.append(wrapper);
  let busy=false;
  async function save(patch,reverting=false) {
    if(busy)return;
    busy=true; feedback.textContent=localText("Conservation…");
    wrapper.inert=true;
    try {
      const previous=data.values;
      data=await api.post(path,patch);
      const changes=Object.keys(previous).filter(k=>previous[k]!==data.values[k] && data.choices[k]?.includes(previous[k]));
      if(changes.length)undo=reverting?null:Object.fromEntries(changes.map(k=>[k,previous[k]]));
      if(reverting||("console" in patch && !("scale" in patch)))manual=false;
      feedback.textContent=localText("Saved · applies on next launch");
    } catch(e) {feedback.textContent=localText("Not saved");ui.report(e);}
    finally {busy=false;wrapper.inert=false;render();ctx.refresh&&ctx.refresh().catch(()=>{});}
  }
  async function resetFile() {
    if(!await ui.confirm({title:localText("Reset the settings file?"),text:localText("Unreadable cognac-settings.json stay next to the name with the mark unreadable, and in its place will appear a file with default values."),danger:true,confirmLabel:localText("Drop it")}))return;
    try{data=await api.post(path+"/reset",{confirm:true});}catch(e){ui.report(e);}
    render();
  }
  function render() {
    drawPresets();
    const list=shown();
    if(tab>=list.length)tab=0;
    const file=data.file||{refused:[]};
    top.replaceChildren(...[
      file.state==="unreadable"?ui.banner({kind:"bad",title:localText("Settings file is not readable"),
        text:file.name+": "+file.why+localText(". Default values shown; The launcher will not replace the file itself, and the launch with it will stop."),
        actions:ui.button({label:localText("Reset the settings file"),kind:"danger",size:"s",onClick:resetFile})}):null,
      file.refused&&file.refused.length?ui.banner({kind:"warn",title:localText("The settings file has values not from the list"),
        text:file.refused.map(r=>r.key+" = "+r.value+(r.newer?localText(" (This Runtime Assembly does not take such a significance)"):"")).join(", ")+localText(". The launcher doesn’t change them until you choose the value; launch will stop with them.")}):null,
      data.problems&&data.problems.length?ui.banner({kind:"warn",title:localText("Some of the settings won’t make it to the game"),text:data.problems.join(" ")}):null].filter(Boolean));
    const short={[localText("Experimental features")]:localText("Technology"),[localText("Game and paths")]:localText("Game"),[localText("Advanced")]:localText("More")};
    tabs.replaceChildren(...list.map(([name],i)=>h("button",{type:"button",title:name,"aria-label":name,"aria-pressed":String(tab===i),
      onclick:()=>{tab=i;render();}},
      h("span",{class:"tab-long"},name),h("span",{class:"tab-short"},short[name]||name))));
    const v=data.values;
    const [tabName,keys,group]=list[tab];
    body.replaceChildren();
    if(group==="experimental") body.append(ui.banner({kind:"warn",title:localText("Experimental features"),
      text:localText("They’re turned off by default, they’re not metered, and each one is only available if it’s declared by an active timer — «Secure launch» Turn them off once without changing the settings."),
      actions:ui.button({label:localText("Secure launch"),size:"s",onClick:()=>safeStart(api,ui)})}));
    for(const key of keys) {
      if(!data.choices[key]?.length)continue;
      let [name,note]=labels[key];
      const lost=gone[key]||{}, options=data.choices[key].filter(x=>!lost[x]||x===v[key]), disabled=(key==="profile"&&v.console==="ps5-pro") || (key==="preset" && v.upscaler!=="dlss") ||
        (["scale","sharp"].includes(key) && v.upscaler==="off") || (key==="scale" && data.native_series_x && !consoleMode());
      if(key==="scale"&&data.native_series_x&&consoleMode())note=localText("Native resolution is now active. Scaling changes will shift the base profile to console.");
      if (key==="scale" && !disabled && !gone.output[v.output]) {
        note+=localText(" About ")+v.output.split("x").map(n=>Math.max(1,Math.min(Math.floor(+n/16),Math.round(+n*+v.scale/16)))*16).join(" × ")+localText(" pixel.");
      }
      if (lost[v[key]]) note=localText("Size ")+v[key].replace("x"," × ")+localText(" There’s no runtime Cognac: The game will launch at its own size — ")+lost[v[key]]+".";
      if (key==="sharp" && v.detail==="1") note+=localText(" The filter is now on City Detail: sharpness hardly works.");
      // Two sharpening filters read the same number differently (RCAS 1 is about NIS 0.4). When the number held was
      // made for the other filter the matching one is OFFERED here; it is set only by this button.
      if (key==="sharp" && data.sharp_note) note+=" "+data.sharp_note;
      const offer=key==="sharp"&&!disabled?data.sharp_offer:null;
      const extra=key==="profile"&&data.profile_notes&&data.profile_notes["metro-plus"]?h("small",{},data.profile_notes["metro-plus"]):
        offer?h("small",{class:"ve-missing"},offer.text+" ",ui.button({label:offer.label,size:"s",onClick:()=>save({sharp:offer.value})})):null;
      if(key==="profile"&&v.console==="ps5-pro"){
        name=localText("Basic detailing");
        note=localText("PS5 Pro Use your settings. Select for basic profiles Series S or Series X.");
      }
      if(key==="upscaler")body.append(h("h3",{class:"ce-section"},localText("Image quality")));
      if(key==="console") {
        const descriptions={"series-s":localText("Light"),"series-x":localText("Detailed"),"ps5-pro":localText("Maximum")};
        const buttons=h("div",{class:"ce-consoles",role:"group","aria-label":name},options.map(x=>h("button",{
          type:"button","aria-pressed":String(x===v[key]),onclick:()=>{
            focusKey="console";
            const patch={console:x,...(consoleMode()?{profile:"console"}:{})};
            if(linked&&consoleMode()&&kits[x]){
              const [output,scale]=kits[x];
              if(!data.preset_scaler||!data.choices.output.includes(output)||!data.choices.scale.includes(scale))
                return ctx.toast("Kit’s unavailable. Check the upscaler or disconnect the screen.","warn");
              Object.assign(patch,{output,scale,upscaler:data.preset_scaler,af:"16x"});
            }
            return save(patch);
          }},
          h("i",{class:"ce-device "+x,"aria-hidden":"true"}),h("b",{},pretty[x]||x),h("small",{},linked&&consoleMode()?kits[x]?.[2]:descriptions[x]||""))));
        const consoleCard=wireHelp(h("section",{class:"ce-console"},h("header",{},h("strong",{},name),
          h("small",{},linked&&consoleMode()?localText("Preset"):localText("Detail"))),buttons,
          consoleMode()?h("label",{class:"ce-linkscreen"},h("input",{type:"checkbox",checked:linked,onchange:e=>{linked=e.target.checked;render();}}),localText("Link resolution and scale")):null),key);
        const qualityCard=h("section",{class:"ce-quality"},h("header",{},headline,resolution),profileBar);
        qualityCard.onfocusin=qualityCard.onmouseenter=()=>showHelp("scale");
        body.append(h("div",{class:"ce-profiles"},consoleCard,qualityCard));
        continue;
      }
      const control=options.join("")==="01"?ui.toggle({checked:v[key]==="1",disabled,ariaLabel:name,
        onChange:value=>save({[key]:value?"1":"0"})}):["upscaler","scale","preset","af","output","cap"].includes(key)?
        choice(key,name,options,disabled):key==="sharp"?
        ui.slider({min:0,max:options.length-1,step:1,value:options.indexOf(v[key]),ariaLabel:name,disabled,
          format:i=>key==="scale"?Math.round(100*Number(options[i]))+" %":options[i],onChange:i=>save({[key]:options[i]})}):
        ui.select({ariaLabel:name,value:v[key],disabled,options:options.map(x=>({value:x,label:valueName(key,options,x)})),
          onChange:x=>save({[key]:x})});
      const resetOne=()=>save({[key]:data.defaults[key],...(key==="scale"&&data.native_series_x&&consoleMode()?{profile:"console"}:{})});
      const reset=ui.iconButton({label:localText("Drop it · ")+name,icon:"undo",size:"s",disabled:v[key]===data.defaults[key],onClick:resetOne});
      const row=field(h,name,note,h("div",{class:"param-controls"},control,reset),extra);
      row.dataset.param=key;
      const copy=row.querySelector(".ve-copy"), description=copy.querySelector("small");
      if(description&&note){
        const hint=h("button",{type:"button",class:"setting-info",title:note,"aria-label":localText("Details · ")+name,
          "aria-expanded":"false",onclick:()=>{
            description.hidden=!description.hidden;
            hint.setAttribute("aria-expanded",String(!description.hidden));
          }},ui.icon("info"));
        description.hidden=true;
        copy.querySelector("strong").after(hint);
      }
      row.oncontextmenu=e=>{
        e.preventDefault();
        const menu=h("div",{class:"context-menu",popover:"auto",style:{left:Math.min(e.clientX,innerWidth-240)+"px",top:Math.min(e.clientY,innerHeight-112)+"px"}},
          ui.button({label:localText("Reset parameter"),size:"s",icon:"undo",disabled:reset.disabled,onClick:()=>{menu.hidePopover();return resetOne();}}),
          ui.button({label:localText("Open the story"),size:"s",icon:"history",onClick:()=>{menu.hidePopover();return history();}}));
        menu.ontoggle=e=>{if(e.newState==="closed")menu.remove();};
        document.body.append(menu);menu.showPopover();menu.querySelector("button:enabled")?.focus();
      };
      body.append(wireHelp(row,key));
    }
    // The optional switches of this tab. Weather and time of day are not drawn at all while the runtime has no such
    // selector: one honest line says so, nothing looks as if it worked.
    const order=["fg","fg_gen","reflex","texture_detail","native_math","detail"];
    const rank=k=>order.includes(k)?order.indexOf(k):order.length;
    const rows=data.optional.filter(r=>onTab(r,group)&&visible(r));
    if(group==="picture")rows.sort((a,b)=>rank(a.key)-rank(b.key));
    let noWorld=false;
    for(const row of rows) {
      if((row.key==="weather"||row.key==="time")&&!row.available){noWorld=true;continue;}
      if(row.key==="fg_gen"&&v.fg==="off")continue;
      if(group==="picture"&&["fg","reflex","texture_detail"].includes(row.key))
        body.append(h("h3",{class:"ce-section"},{fg:localText("Frame generation"),reflex:localText("Input latency"),texture_detail:localText("Detail")}[row.key]));
      const entry=row.key==="fg"&&!advanced()?{...row,values:row.values.filter(q=>!q.reason||q.value===v.fg)}:row;
      const opt=optionalRow(h,ui,entry,v,save);
      body.append(wireHelp(opt,row.key));
      if(row.key==="fg"&&v.fg!=="off") body.append(field(h,localText("Basic and weekend FPS"),
        localText("Base FPS — The game itself: it shows «Monitor». Weekend FPS generationally ")+v.fg.replace("x","×")+localText(" — baseline ")+v.fg.replace("x","")+localText(": It’s a calculation, not a measurement."),
        h("span",{class:"ve-flag note"},"lower")));
    }
    showHelp(body.querySelector('[data-param="'+focusKey+'"]')?focusKey:(body.querySelector("[data-param]")?.dataset.param||"console"));
    if(noWorld) body.append(field(h,localText("Weather and time of day"),localText("There is no choice of weather or time in this runtime."),h("span",{class:"ve-flag note"},"free-time")));
    if (group==="picture"&&advanced()) body.append(field(h,localText("Menu F10 play"),localText("Changes in F10 Act before you leave the game: each launch from the launcher starts with the settings selected here «Restart the game» purely F10 — The choice will remain until the exit."),h("span",{class:"ve-flag note"},"single-session")));
    if (tabName===localText("Game and paths")) body.append(field(h,localText("Game"),data.game||localText("Folder not selected"),ui.button({label:localText("Settings"),onClick:()=>ctx.go("settings")})),
      field(h,"rantheim",data.root,ui.button({label:localText("Components"),onClick:()=>ctx.go("components")})));
  }
  function navigate(){
    const key=ctx.route()[0];
    tab=Math.max(0,shown().findIndex(([,keys,g])=>keys.includes(key)||data.optional.some(r=>r.key===key&&onTab(r,g))));
    render();
    requestAnimationFrame(()=>{
      if(ctx.signal.aborted)return;
      if(key==="history"){ctx.setRoute([]);history().catch(ui.report);return;}
      const row=Array.from(body.querySelectorAll("[data-param]")).find(r=>r.dataset.param===key&&key);
      if(row){showHelp(key);row.scrollIntoView({block:"center"});row.querySelector("select,button:enabled,input")?.focus({preventScroll:true});}
    });
  }
  ctx.on("route",navigate);
  document.addEventListener("ce:mode",render,{signal:ctx.signal});
  navigate(); return true;
}

export async function pc(el,ctx) {
  const {api,ui}=ctx, {h}=ui;
  async function load(refresh) {
    el.replaceChildren(ui.skeleton({height:"9rem"}));
    const info=await api.get("/api/runtimes/pc",refresh?{refresh:1}:null,{signal:ctx.signal});
    if(!info.active){el.replaceChildren();return;}
    const n=info.checks.filter(c=>c.state==="warn").length;
    const advice=info.recommendation||{};
    // The one recommendation, for the selected card and the output the settings hold now: its own label, and the
    // changes said old → new before anything is written.
    const apply=async()=>{
      if(await ui.confirm({title:localText("Apply recommended settings?"),text:(advice.label||localText("Recommendation"))+
        (advice.measured?localText(" — Values measured on a reference PC."):localText(" — starting point, no measurements for this GPU."))+
        localText(" Settings Windows will not change."),items:info.changes.map(c=>c.label+": "+c.old+" → "+c.new),confirmLabel:localText("Apply")})){
        await api.post(path,info.recommended);ctx.toast("Settings saved","ok");await load(false);
      }
    };
    const pick=info.adapters.length>1?h("select",{"aria-label":localText("video card for calculation"),
      onchange:async e=>{await api.post("/api/hardware/pc/select",{adapter:e.target.value});await load(false);}},
      info.adapters.map(a=>h("option",{value:a.id,selected:a.id===info.selected},a.name+" · "+a.kind_name+(a.vram_gb?" · "+a.vram_gb+localText(" GB"):"")))):null;
    el.replaceChildren(...[
      info.fixture?ui.banner({kind:"info",title:localText("Equipment test data"),text:info.fixture.note+": "+info.fixture.title}):null,
      advice.prompt?ui.banner({kind:"warn",title:advice.label,text:advice.prompt,
        actions:ui.button({label:localText("Tuning"),size:"s",onClick:()=>ctx.go("tuning")})}):null,
      h("section",{class:"ve-panel"},
      h("div",{class:"ve-head"},h("strong",localText("Verification Cognac")),
        h("span",{class:"ve-flag "+(n?"warn":"")},n?localText("Need attention · ")+n:localText("It’s all right")),
        ui.button({label:localText("Update the data"),icon:"refresh",size:"s",onClick:()=>load(true)}),
        ui.button({label:localText("Tuning"),size:"s",onClick:()=>ctx.go("tuning")}),
        info.changes.length?ui.button({label:advice.label||localText("Recommendation"),kind:"primary",size:"s",onClick:apply}):
          h("span",{class:"ve-flag"},(advice.label||localText("Recommendation"))+localText(" · already applied"))),
      pick?field(h,localText("video card for calculation"),localText("There are several video adapters in the system Windows Considers it highly productive; Here you can choose which settings to select."),pick):null,
      info.checks.map(c=>field(h,c.label,c.text,h("span",{class:"ve-flag "+c.state},
        {ok:localText("Ready"),note:"info",warn:localText("Check it out")}[c.state]))))].filter(Boolean));
  }
  await load(false);
}

// The update banner and the update centre live in updates.js (signed manifests, launcher and runtime); this name is
// kept for app.js and for pages written against launcher 1.3.
export { autoUpdate } from "./updates.js";
