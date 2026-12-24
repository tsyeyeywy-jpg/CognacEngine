import {t as localText} from "./i18n.js";
import {lang,LANGUAGES,t} from "./i18n.js";
import {h,icon,button,modal} from "./ui.js";
import {labels} from "./cognac.js";
import {announcement} from "./updates.js";

const read=(key,def)=>{try{return JSON.parse(localStorage.getItem("ce."+key))??def;}catch{return def;}};
function keep(key,value){try{localStorage.setItem("ce."+key,JSON.stringify(value));}catch{/* Private session */}}
let notices=read("events",[]);
if(!Array.isArray(notices)) notices=[];
let bellCount;
export function recordNotice(text,kind="info"){
  if(!text||notices[0]?.text===text&&Date.now()-notices[0].time<5000)return;
  notices=[{text:String(text).slice(0,400),time:Date.now(),kind},...notices].slice(0,40);
  keep("events",notices);
  if(bellCount)bellCount.hidden=false;
}
export function desktop({shell,go,on,renderNav,markNav,theme,changeLanguage}){
  const root=document.documentElement;
  root.dataset.mode=read("advanced",false)?"full":"simple";
  const mode=h("button",{type:"button",class:"top-icon mode"});
  function modeName(){
    const full=root.dataset.mode==="full";
    mode.replaceChildren(icon("density"),h("span",{},full?localText("Expanded"):localText("Normal")));
    mode.setAttribute("aria-label",full?localText("Hide additional sections"):localText("Show all sections"));
    mode.title=full?localText("Hide additional sections"):localText("Show all sections");
    mode.setAttribute("aria-pressed",String(full));
  }
  modeName();
  mode.onclick=()=>{
    const full=root.dataset.mode!=="full";
    root.dataset.mode=full?"full":"simple";keep("advanced",full);modeName();
    renderNav();markNav(shell.current?.id);
    document.dispatchEvent(new Event("ce:mode"));
  };
  bellCount=h("i",{hidden:true});
  const bell=h("button",{class:"top-icon",title:localText("Notifications"),"aria-label":localText("Notifications"),onclick:()=>{
    bellCount.hidden=true;
    const body=h("div",{class:"events"});
    function draw(){
      body.replaceChildren(...notices.map(n=>h("div",{class:"event "+n.kind},icon(n.kind==="bad"?"alert":"bell"),
        h("span",{},n.text),h("small",{},new Date(n.time).toLocaleString(lang,{day:"2-digit",month:"2-digit",hour:"2-digit",minute:"2-digit"})))));
      if(!notices.length)body.append(h("p",{class:"muted"},localText("No new notifications.")));
      else body.append(button({label:localText("Clear history"),size:"s",onClick:()=>{notices=[];keep("events",[]);draw();}}));
    }
    draw();modal({title:localText("Notifications"),body,actions:[{label:localText("Updates"),value:"releases"},{label:localText("Close"),value:true}]}).open()
      .then(action=>{if(action==="releases")go("releases");});
  }},icon("bell"),bellCount);
  let previousRelease="";
  on("updates",s=>{
    const title=announcement(s);
    if(title&&!s.snoozed&&!s.busy&&title!==previousRelease)recordNotice(title);
    previousRelease=title;
  });
  on("job",v=>{if(["done","error","failed"].includes(v.state))recordNotice((v.title||localText("Task"))+" · "+(v.error||localText("Completed")),v.state==="done"?"ok":"bad");});
  on("transfer",v=>recordNotice(v.text,v.kind));
  const extra=[
    [localText("Game folder"),"settings","folder","playbook"],
    [localText("Appearance"),"settings","palette",localText("color theme of the palette button appearance"),"theme"],
    [localText("Publications"),"home","package",localText("ultimate edition vice city pack wiss city kit"),"editions"],
    [localText("History of settings"),"graphics","history",localText("resetting the reset"),"history"],
    [localText("Import of conservation"),"saves","upload",localText("saves from another folder assembly zip progression")],
    [localText("Session and Launch History"),"home","clock","stop","session"],
    [localText("Checking libraries"),"components","shield-check",localText("fsr dlss sdl directx d3d12 agility component")],
    [localText("Tests PresentMon"),"monitor","activity",localText("csv productivity fps friezes")],
  ];
  function palette(){
    const commands=[...shell.pages.values()].map(p=>[p.title,p.id,p.icon,""]).concat(extra);
    if(shell.state.runtimes?.active?.adapter==="cognac-package"){
      for(const [id,[name,info]] of Object.entries(labels))if(id!=="menu_layout"||["1.4.0.1","1.4.0.2","1.4.0.3","1.4.0.4"].includes(shell.state.runtimes.active.version))commands.push([name,"graphics","sliders",id+" "+info,id]);
    }
    const dlg=h("dialog",{class:"palette-panel","aria-label":localText("Search for settings and sections")});
    const input=h("input",{placeholder:localText("Setup, partition or action"),type:"search","aria-label":localText("Search"),autocomplete:"off"});
    const list=h("div",{class:"results",role:"listbox"});
    let index=0,found=[];
    function select(i){
      index=i;
      Array.from(list.children).forEach((n,k)=>n.setAttribute("aria-selected",String(k===i)));
      list.children[i]?.scrollIntoView({block:"nearest"});
    }
    function open(i){
      const item=found[i]; if(!item)return;
      dlg.close();if(item[4]==="theme"){theme().catch(e=>recordNotice(e.message,"bad"));return;}go(item[1],item[4]?[item[4]]:[]);
    }
    function filter(){
      const needle=input.value.trim().toLowerCase().split(/\s+/);
      found=commands.filter(([name,id,,terms])=>needle.every(s=>(name+" "+id+" "+terms).toLowerCase().includes(s)));
      list.replaceChildren(...found.map(([name,id,ic],i)=>h("button",{type:"button",role:"option",onclick:()=>open(i)},icon(ic),
        h("span",{},name),h("small",{},shell.pages.get(id).title))));
      if(!found.length) list.append(h("p",{},localText("No match")));
      select(0);
    }
    input.oninput=filter;
    input.onkeydown=e=>{
      if(found.length&&["ArrowDown","ArrowUp","Enter"].includes(e.key)){
        e.preventDefault();if(e.key==="Enter")open(index);
        else select((index+(e.key==="ArrowDown"?1:-1)+found.length)%found.length);
      }
    };
    dlg.append(h("div",{class:"search-row"},icon("search"),input,h("kbd",{},"Esc")),list);
    dlg.onclick=e=>{if(e.target===dlg)dlg.close();};
    dlg.onclose=()=>dlg.remove();document.body.append(dlg);dlg.showModal();filter();input.focus();
  }
  document.addEventListener("keydown",e=>{
    if(document.querySelector("dialog[open]")||e.defaultPrevented)return;
    if(e.ctrlKey&&(e.code==="KeyK"||e.code==="KeyF")){e.preventDefault();palette();}
    if(e.altKey&&/^Digit[1-9]$/.test(e.code)){
      const page=document.querySelectorAll(".nav__item")[Number(e.code.at(-1))-1];
      if(page){e.preventDefault();page.click();}
    }
  });
  const language=h("select",{class:"ce-language","aria-label":t("Interface language"),title:t("Interface language"),
    onchange:async()=>{
      language.disabled=true;
      try{await changeLanguage(language.value);}
      catch(err){language.value=lang;recordNotice(err.message,"bad");}
      finally{language.disabled=false;}
    }},LANGUAGES.map(item=>h("option",{value:item.code,selected:item.code===lang},item.name)));
  return h("header",{class:"desktop-bar"},h("span",{class:"crumb"}),
    h("button",{class:"open-search",title:localText("Searching for settings · Ctrl+K"),"aria-label":localText("Searching for settings"),onclick:palette},icon("search"),h("span",{},localText("Searching for settings")),h("kbd",{},"Ctrl K")),
    language,button({class:"top-icon theme-open",kind:"ghost",icon:"palette",title:localText("Appearance"),ariaLabel:localText("Appearance"),iconOnly:true,onClick:theme}),mode,bell);
}
