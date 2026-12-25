import {LOCALE,lang,setLanguage,t} from "./i18n.js";
import {say} from "./english.js";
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
export function desktop({shell,api,go,on,renderNav,markNav,theme}){
  const root=document.documentElement;
  if(window.cognacDesktop)root.dataset.desktop="true";
  root.dataset.mode=read("advanced",false)?"full":"simple";
  const mode=h("button",{type:"button",class:"top-icon mode"});
  function modeName(){
    const full=root.dataset.mode==="full";
    mode.replaceChildren(icon("density"),h("span",{},full?"Расширенный":"Обычный"));
    mode.setAttribute("aria-label",full?"Скрыть дополнительные разделы":"Показать все разделы");
    mode.title=full?"Скрыть дополнительные разделы":"Показать все разделы";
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
  const bell=h("button",{class:"top-icon",title:"Уведомления","aria-label":"Уведомления",onclick:()=>{
    bellCount.hidden=true;
    const body=h("div",{class:"events"});
    function draw(){
      body.replaceChildren(...notices.map(n=>h("div",{class:"event "+n.kind},icon(n.kind==="bad"?"alert":"bell"),
        h("span",{},n.text),h("small",{},new Date(n.time).toLocaleString(LOCALE,{day:"2-digit",month:"2-digit",hour:"2-digit",minute:"2-digit"})))));
      if(!notices.length)body.append(h("p",{class:"muted"},"Новых уведомлений нет."));
      else body.append(button({label:"Очистить историю",size:"s",onClick:()=>{notices=[];keep("events",[]);draw();}}));
    }
    draw();modal({title:"Уведомления",body,actions:[{label:"Обновления",value:"releases"},{label:"Закрыть",value:true}]}).open()
      .then(action=>{if(action==="releases")go("releases");});
  }},icon("bell"),bellCount);
  let previousRelease="";
  on("updates",s=>{
    root.toggleAttribute("data-updating",!!s.busy);
    const title=announcement(s);
    if(title&&!s.snoozed&&!s.busy&&title!==previousRelease)recordNotice(title);
    previousRelease=title;
  });
  on("job",v=>{if(["done","error","failed"].includes(v.state))recordNotice((v.title||"Задание")+" · "+(v.error||"Завершено"),v.state==="done"?"ok":"bad");});
  on("transfer",v=>recordNotice(v.text,v.kind));
  const extra=[
    ["Папка игры","settings","folder","путь файлы игры каталог"],
    ["Оформление","settings","palette","цвет тема кнопки палитра внешний вид","theme"],
    ["Издания","home","package","ultimate edition vice city pack вайс сити набор","editions"],
    ["История настроек","graphics","history","сброс отмена вернуть восстановить","history"],
    ["Импорт сохранений","saves","upload","сейвы из другой сборки папка zip прогресс перенос"],
    ["Сеанс и история запусков","home","clock","запустить остановить","session"],
    ["Проверка библиотек","components","shield-check","fsr dlss sdl directx d3d12 agility компоненты"],
    ["Тесты PresentMon","monitor","activity","csv производительность fps фризы"],
  ];
  function palette(){
    const commands=[...shell.pages.values()].map(p=>[p.title,p.id,p.icon,""]).concat(extra);
    if(shell.state.runtimes?.active?.adapter==="cognac-package"){
      for(const [id,[name,info]] of Object.entries(labels))if(id!=="menu_layout"||["1.4.0.1","1.4.0.2","1.4.0.3","1.4.0.4"].includes(shell.state.runtimes.active.version))commands.push([name,"graphics","sliders",id+" "+info,id]);
    }
    const dlg=h("dialog",{class:"palette-panel","aria-label":"Поиск настроек и разделов"});
    const input=h("input",{placeholder:"Настройка, раздел или действие",type:"search","aria-label":"Поиск",autocomplete:"off"});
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
      found=commands.filter(([name,id,,terms])=>needle.every(s=>(name+" "+say(name)+" "+id+" "+terms+" "+say(terms)).toLowerCase().includes(s)));
      list.replaceChildren(...found.map(([name,id,ic],i)=>h("button",{type:"button",role:"option",onclick:()=>open(i)},icon(ic),
        h("span",{},name),h("small",{},shell.pages.get(id).title))));
      if(!found.length) list.append(h("p",{},"Совпадений нет"));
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
  const language=button({label:lang.toUpperCase(),title:t("Interface language"),class:"top-icon language",kind:"ghost",
    onClick:async()=>{
      const language=lang==="en"?"ru":"en";
      await api.post("/api/appearance/set",{language});
      if(setLanguage(language))window.location.reload();
    }});
  return h("header",{class:"desktop-bar"},h("span",{class:"crumb"}),
    h("span",{class:"preview-mode",hidden:true},lang==="en"?"Preview":"Просмотр"),
    h("button",{class:"open-search",title:"Поиск настроек · Ctrl+K","aria-label":"Поиск настроек",onclick:palette},icon("search"),h("span",{},"Поиск настроек"),h("kbd",{},"Ctrl K")),
    language,button({class:"top-icon theme-open",kind:"ghost",icon:"palette",title:"Оформление",ariaLabel:"Оформление",iconOnly:true,onClick:theme}),mode,bell);
}
