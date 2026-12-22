// Cognac Launcher: the Cognac runtime package's own panels (the settings of cognac-settings.json, the PC check, the
// optional switches a runtime declares in cognac-features.json, the notices every page shows). They talk only to
// the launcher's own routes through ctx.api: /api/runtimes/cognac (settings), /api/runtimes/pc (the check and the one
// recommendation of backend/machine.py), /api/runtimes/notices (what must be said before and after a start).
const path = "/api/runtimes/cognac";
// A tab's own settings, then the optional switches of that group (backend/features.py OPTIONAL "group").
const groups = [
  ["Графика", ["menu_layout","profile","console","mode","output","hdr","tearing","vsync","cap","pacing","af"], "picture"],
  ["Апскейлинг и кадры", ["upscaler","scale","preset","sharp"], "frames"],
  ["Экспериментальные функции", [], "experimental"],
  ["Мир игры", [], "world"],
  ["Управление", ["controls","prompts","triggers"], null],
  ["Игра и пути", ["intro","mods"], null],
  ["Дополнительно", ["mips","warm"], null]
];
export const labels = {
  menu_layout:["Меню F10","Компактная панель справа. Tab или Q и E меняют вкладку. Стрелки меняют значение. В City 1.4.0.4 клавиша M переключает Simple и Advanced. Также работают G и L3."],
  profile:["Профиль графики","Metro сохраняет масштаб 0,667 и фильтрацию 16×, снижает нагрузку от теней, воды и света; резкость — та, что выбрана ниже. В «Качестве» действуют стандартные эффекты игры."],
  console:["Профиль консоли","Series S использует меньше памяти. Series X повышает нагрузку."],
  mode:["Окно игры","Разворачивать на весь экран или открывать в отдельном окне."],
  output:["Разрешение","Размер изображения после апскейлинга, до вывода на монитор."],
  hdr:["HDR10","Для HDR включите этот режим и в Windows."],
  tearing:["Разрешить разрывы кадра","Снижает задержку при поддержке VRR. Отключает VSync."],
  vsync:["Вертикальная синхронизация","Синхронизирует вывод с монитором. Отключает разрывы."],
  cap:["Лимит FPS","Верхняя граница частоты кадров: это цель, а не замер. 25 FPS соответствует 40 мс на кадр."],
  pacing:["Равномерная подача кадров","После задержки движок не пытается догнать пропущенный кадр."],
  af:["Фильтрация текстур","Чёткость дорог и фасадов, видимых под углом."],
  upscaler:["Масштабирование","При отключении игра рендерит в ⅔ размера по каждой оси. Для полного разрешения выберите «Нативное»."],
  scale:["Масштаб рендера","Чем больше доля, тем больше деталей и нагрузка на GPU."],
  sharp:["Резкость","Слишком высокая резкость усиливает рябь мелких деталей."],
  preset:["Модель DLSS","K используется по умолчанию."],
  controls:["Устройство ввода","Выбор между клавиатурой и геймпадом."],
  prompts:["Подсказки кнопок","Вид подсказок в игре."],
  triggers:["Адаптивные триггеры","Для совместимых контроллеров DualSense."],
  mods:["Моды","Загружать моды при запуске игры. Если установлен Cognac Trainer, F4 открывает меню одиночной игры."],
  intro:["Заставка","Показывать вступительное видео."],
  mips:["Кэш текстур, МиБ","Верхний предел для сохранённых уровней детализации текстур."],
  warm:["Прогрев по индексу","Повторное использование списка известных пайплайнов."]
};
const pretty = {compact:"Справа",wide:"Широкое","series-s":"Series S","series-x":"Series X","series-x-performance":"Series X Performance","1440p-balanced":"1440p Balanced","1440p-quality":"1440p Quality",street:"Город · 7 ГиБ",metro:"Город · Metro","metro-plus":"Metro+ 2К — новая графика, на проверку",
  clear:"City Clear",quality:"Качество",balanced:"Баланс",
  performance:"Производительность",stable25:"Стабильные 25 FPS",city:"City (прежний)",classic:"Classic (прежний)",
  windowed:"В окне",borderless:"Без рамки",auto:"Авто",mnk:"Клавиатура",pad:"Геймпад",
  keys:"Клавиши",xbox:"Xbox",playstation:"PlayStation",off:"Выкл",dlss:"DLSS",fsr:"FSR","2x":"2×"};
// A size the script takes and no Cognac runtime has (backend/machine.py NEAREST_OUTPUT): offered no more; a settings
// file that holds it keeps it, with the words.
const gone = {output:{"1600x900":"1920 × 1080"}};
const field = (h,label,note,control,extra) => h("div",{class:"ve-row"},
  h("div",{class:"ve-copy"},h("strong",label),h("small",note),extra||null),control);
const valueName = (key,list,x) => list.join("")==="01"?(x==="1"?"Вкл":"Выкл"):pretty[x]||x;

/** One optional switch (a row of data.optional) as a settings row: disabled with its reason when the active runtime
 *  does not have it, each unavailable value with its own reason. */
function optionalRow(h,ui,row,values,save) {
  const value=values[row.key];
  const reasons=[];
  let off=!row.available, why=row.reason;
  if(row.with && values[row.with]!==undefined) {
    const parentOff=["0","off"].includes(values[row.with]);
    if(parentOff && row.available){off=true;why="Доступно, когда включён переключатель выше.";}
  }
  let control;
  if(row.toggle) {
    const blocked=row.blocked||null;
    control=h("div",{class:"ve-segments"},[[row.off_value,"Выкл"],[row.on_value,"Вкл"]].map(([x,name])=>h("button",{
      type:"button",disabled:(off&&!(x===row.off_value&&value===row.on_value))||(x===row.on_value&&Boolean(blocked)&&value!==x),title:x===row.on_value&&blocked?blocked:"",
      "aria-label":row.label+" · "+name,"aria-pressed":String(x===value),onclick:()=>save({[row.key]:x})},name)));
    if(blocked&&!off)reasons.push(blocked);
  } else if(row.key==="reflex") {
    control=h("div",{class:"ve-segments",role:"group","aria-label":row.label},row.values.map(v=>h("button",{
      type:"button",disabled:off||Boolean(v.reason),title:v.reason||v.label,
      "aria-label":"NVIDIA Reflex · "+v.label,"aria-pressed":String(value===v.value),onclick:()=>save({reflex:v.value})},
      v.value==="preset"?"Профиль":v.value==="boost"?"Boost":v.label)));
    const reason=row.values.find(v=>v.reason)?.reason;
    if(!off&&reason)reasons.push(reason);
  } else if(row.number) {
    control=ui.slider({min:row.number[0],max:row.number[1],step:0.1,value:Number(value),disabled:off,ariaLabel:row.label,
      format:v=>Number(v).toFixed(1).replace(".",",")+"°",onChange:v=>save({[row.key]:Number(v).toFixed(1)})});
  } else {
    control=h("select",{"aria-label":row.label,disabled:off,onchange:e=>save({[row.key]:e.target.value})},
      row.values.map(v=>h("option",{value:v.value,selected:v.value===value,disabled:Boolean(v.reason)&&v.value!==value,
        title:v.reason||""},v.label+(v.reason?" — недоступно":""))));
    const seen=new Map();
    for(const v of row.values) if(v.reason){seen.set(v.reason,[...(seen.get(v.reason)||[]),v.label]);}
    if(!off)for(const [reason,names] of seen)reasons.push(names.join(", ")+": "+reason);
  }
  const extra=h("span",{},
    off&&why?h("small",{class:"ve-missing"},"Недоступно: "+why):null,
    !off&&row.note?h("small",{class:"ve-missing"},row.note):null,
    reasons.map(text=>h("small",{class:"ve-missing"},text)),
    row.quick?null:h("small",{},"Меняется со следующего запуска."));
  return field(h,h("span",{},row.label,row.experimental?h("span",{class:"ve-tag"},"Эксперимент"):null),row.hint,control,extra);
}

/** The optional switches named by `keys`, drawn into `el` (the page "Подбор настроек" shows frame generation, Frame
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
      h("small",{},"Сохраняется для следующего запуска")):null);
    for(const r of rows){
      const row=quick?{...r,quick:true,hint:r.key==="reflex"?"Boost удерживает высокую частоту видеокарты.":
        r.available?r.hint:""}:r;
      section.append(optionalRow(h,ui,row,data.values,async patch=>{
        section.inert=true;
        try{
          data=await api.post(path,patch);
          if(quick&&!ctx.signal.aborted)ctx.toast("Настройки NVIDIA сохранены","ok");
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
    items.push(ui.banner({kind:{bad:"bad",info:"info"}[a.level]||"warn",title:a.when==="after"?"Последний запуск":"Перед запуском",text:a.text,
      actions:a.action&&go?ui.button({label:a.action.label,size:"s",onClick:()=>go(a.action.page)}):null,
      onClose:a.key?()=>{try{localStorage.setItem(AWAY,a.key);}catch(e){/* told again next time */}}:null}));
  }
  const offer=data.safe_offer;
  if(offer) {
    items.push(ui.banner({kind:"warn",title:"Запуск с экспериментальными функциями не удался",
      text:offer.text+" Безопасный запуск выключит их на один раз; настройки, кэши и сохранения не изменятся.",
      actions:h("span",{},ui.button({label:"Безопасный запуск",kind:"primary",size:"s",onClick:()=>safeStart(api,ui)}))}));
  }
  el.replaceChildren(...items);
}

/** «Безопасный запуск»: one start with the experimental features off (COGNAC_SAFE_MODE=1); nothing is written. */
export async function safeStart(api,ui) {
  if(!await ui.confirm({title:"Безопасный запуск?",text:"Игра запустится один раз без экспериментальных функций (Frame Warp, Neural Rendering, MFG-Unlocker, асинхронный compute, новые строки картинки), а вместо профиля Metro+ — с Metro. Сохранённые настройки, кэши и сохранения не изменятся.",confirmLabel:"Запустить"}))return;
  const answer=await api.post("/api/runner/play",{safe:true});
  if(answer&&answer.preview)await ui.modal({title:"Режим просмотра: команда безопасного запуска",
    body:ui.h("pre",{class:"mono selectable"},(answer.would_run||[]).join(" ")),actions:[{label:"Закрыть",kind:"primary",value:true}]}).open();
}

export async function options(el,ctx) {
  const {ui,api}=ctx, {h}=ui;
  let data=await api.get(path,null,{signal:ctx.signal});
  if (!data.active) return false;
  let tab=0;
  const feedback=h("span",{class:"ve-flag","aria-live":"polite"},"Автосохранение");
  const body=h("div"), tabs=h("div",{class:"ve-tabs"}), top=h("div");
  const advanced=()=>document.documentElement.dataset.mode==="full";
  const visible=r=>r.available||advanced()||(r.key==="neural"&&data.features?.includes("neural-rendering"));
  const shown=()=>groups.filter(([,,group])=>!group||["picture","frames"].includes(group)||data.optional.some(r=>r.group===group&&visible(r)));
  const history=async()=>{
    const {items}=await api.get("/api/runtimes/profiles",null,{signal:ctx.signal});
    const list=h("div",{class:"history-list"});
    const dialog=ui.modal({title:"История настроек",body:list,actions:[{label:"Закрыть",value:true}]});
    if(!items.length)list.append(h("p",{},"Здесь будут сохранены предыдущие значения после первого изменения."));
    for(const item of items){
      const changes=Object.entries(item.diff).map(([k,v])=>(labels[k]?.[0]||data.optional.find(r=>r.key===k)?.label||k)+" · "+(pretty[data.values[k]]||data.values[k])+" → "+(pretty[v]||v));
      list.append(h("div",{class:"ve-row"},h("div",{class:"ve-copy"},h("strong",{},new Date(item.time*1000).toLocaleString("ru-RU")),
        changes.length?changes.map(line=>h("small",{},line)):h("small",{},"Текущие значения")),
        ui.button({label:"Вернуть",size:"s",disabled:!changes.length,onClick:async()=>{
          data=await api.post("/api/runtimes/profiles",{id:item.id,diff:item.diff});
          dialog.el.close();render();ctx.toast("Профиль восстановлен","ok");await ctx.refresh();
        }})));
    }
    await dialog.open();
  };
  const presets=[
    ["Series X Performance",{profile:"series-x-performance",console:"series-x",output:"2560x1440",scale:"0.75",cap:"40",af:"16x",mips:"1024",texture_detail:"0",pacing:"1",fg:"off"},"Рендер 1080p. Меньше нагрузка на видеокарту: полные текстуры, лёгкие тени и свет."],
    ["1440p Balanced",{profile:"1440p-balanced",console:"series-x",output:"2560x1440",scale:"0.75",cap:"40",af:"16x",mips:"1024",texture_detail:"0",pacing:"1",fg:"off"},"Рендер 1080p. Свет, тени и отражения уровня Series X, чёткие материалы."],
    ["1440p Quality",{profile:"1440p-quality",console:"series-x",output:"2560x1440",scale:"0.75",cap:"40",af:"16x",mips:"1536",texture_detail:"0",pacing:"1",fg:"off"},"Трассировка теней, свет и отражения выше Series X. Для сцен и скриншотов: RTX 3060 не держит 25 FPS в городе."],
    ["Город · 1080p",{profile:"street",console:"series-x",scale:"0.75",cap:"40",af:"8x",pacing:"0",vsync:"0",mips:"256",texture_detail:"1",fg:"off",frame_warp:"0",neural:"0",warm:"1"},"Рендер 1080p при выводе 1440p, меньше деталей вдали. Полный пул подгрузки игры: без мерцания текстур."],
    ["Нативное",{profile:"street",console:"series-x",scale:"1",cap:"40",af:"8x",pacing:"0",vsync:"0",mips:"256",texture_detail:"1",fg:"off",frame_warp:"0",neural:"0",warm:"1"},"Полное разрешение со сглаживанием, без увеличения изображения и генерации кадров. Нагрузка на GPU выше."],
    ["Макс. FPS",{profile:"performance",scale:"0.42",cap:"120",af:"8x",pacing:"0",vsync:"0"},"Меньше пикселей, ниже чёткость. Лимит 120 FPS."],
    ["Скорость",{profile:"performance",scale:"0.5",cap:"60",af:"8x",pacing:"0"},"Рендер в половинном разрешении по каждой оси."],
    ["Баланс",{profile:"balanced",scale:"0.58",cap:"60",af:"16x",pacing:"0"},"Умеренная нагрузка, фильтрация 16×."],
    ["Качество",{profile:"quality",scale:"0.667",cap:"60",af:"16x",pacing:"0"},"Стандартные эффекты и более чёткая картинка."],
    ["Ультра",{profile:"quality",scale:"1",cap:"60",af:"16x",mips:"2560",pacing:"0"},"Полное разрешение. Повышенная нагрузка на GPU и память."],
  ];
  const presetBar=h("div",{class:"profile-presets","aria-label":"Быстрый выбор профиля"});
  const symbols=["bolt","gauge","sparkles","activity","monitor","bolt","gauge","sliders","image","sparkles"];
  function drawPresets(){
    const choices=presets.filter(([,patch])=>Object.entries(patch).every(([k,v])=>data.choices[k]?.includes(v)));
    const selected=data.values.upscaler===data.preset_scaler && choices.find(([,patch])=>Object.entries(patch).every(([k,v])=>data.values[k]===v));
    presetBar.replaceChildren(...choices.map(preset=>{
      const [name,patch,hint]=preset,i=presets.indexOf(preset);
      const spec=patch.scale==="1" && data.preset_scaler==="dlss" ? "100% · DLAA" : Math.round(Number(patch.scale)*100)+"% · до "+patch.cap+" FPS";
      return h("button",{type:"button",title:hint,"aria-label":name,
      "aria-pressed":selected?.[0]===name,onclick:()=>{
        if(!data.preset_scaler) return ctx.toast("Установите DLSS или FSR в разделе «Компоненты», чтобы применять масштаб профиля.","warn");
        return save({...patch,upscaler:data.preset_scaler});
      }},
        ui.icon(symbols[i]),h("span",{},h("strong",{},name),h("small",{},spec)));
    }),
      h("small",{},data.values.profile==="street"?"Рендер 1080p · Полный пул подгрузки игры · Снижена детализация вдали":selected?"":"Свой профиль"));
  }
  // «Сбросить вкладку»: only what differs, said before anything is written (it used to write 1920x1080 at once).
  const reset=async()=>{
    const [name,keys,group]=shown()[tab];
    const all=[...keys,...data.optional.filter(r=>r.group===group&&r.available).map(r=>r.key)];
    const patch=Object.fromEntries(all.filter(k=>data.values[k]!==data.defaults[k]&&data.choices[k].includes(data.defaults[k])).map(k=>[k,data.defaults[k]]));
    const names=Object.entries(patch).map(([k,v])=>{
      const row=data.optional.find(r=>r.key===k);
      const text=x=>row?(row.values.find(o=>o.value===x)||{label:x}).label:valueName(k,data.choices[k],x);
      return (row?row.label:labels[k][0])+": "+text(data.values[k])+" → "+text(v);});
    if(!names.length){ctx.toast("На этой вкладке всё по умолчанию.","info");return;}
    if(await ui.confirm({title:"Сбросить вкладку «"+name+"»?",text:"Эти значения вернутся к значениям по умолчанию. Остальные вкладки не изменятся.",items:names,confirmLabel:"Сбросить"}))await save(patch);
  };
  const wrapper=h("section",{class:"ve-panel profile-editor"},
    h("div",{class:"ve-head"},h("strong","Быстрые профили"),feedback,ui.button({label:"История",icon:"history",size:"s",onClick:history}),ui.button({label:"Сбросить вкладку",size:"s",onClick:reset})),presetBar,top,tabs,body);
  el.append(wrapper);
  let busy=false;
  async function save(patch) {
    if(busy)return;
    busy=true; feedback.textContent="Сохранение…";
    wrapper.inert=true;
    try {
      data=await api.post(path,patch);
      feedback.textContent="Сохранено · со следующего запуска";
    } catch(e) {feedback.textContent="Не сохранено";ui.report(e);}
    finally {busy=false;wrapper.inert=false;render();ctx.refresh&&ctx.refresh().catch(()=>{});}
  }
  async function resetFile() {
    if(!await ui.confirm({title:"Сбросить файл настроек?",text:"Нечитаемый cognac-settings.json останется рядом под именем с пометкой unreadable, а на его месте появится файл со значениями по умолчанию.",danger:true,confirmLabel:"Сбросить"}))return;
    try{data=await api.post(path+"/reset",{confirm:true});}catch(e){ui.report(e);}
    render();
  }
  function render() {
    drawPresets();
    const list=shown();
    if(tab>=list.length)tab=0;
    const file=data.file||{refused:[]};
    top.replaceChildren(...[
      file.state==="unreadable"?ui.banner({kind:"bad",title:"Файл настроек не читается",
        text:file.name+": "+file.why+". Показаны значения по умолчанию; лаунчер не заменит файл сам, а запуск с ним остановится.",
        actions:ui.button({label:"Сбросить файл настроек",kind:"danger",size:"s",onClick:resetFile})}):null,
      file.refused&&file.refused.length?ui.banner({kind:"warn",title:"В файле настроек есть значения не из списка",
        text:file.refused.map(r=>r.key+" = "+r.value+(r.newer?" (эта сборка рантайма такого значения не принимает)":"")).join(", ")+". Лаунчер их не меняет, пока вы сами не выберете значение; запуск с ними остановится."}):null,
      data.problems&&data.problems.length?ui.banner({kind:"warn",title:"Часть настроек не дойдёт до игры",text:data.problems.join(" ")}):null].filter(Boolean));
    const short={"Апскейлинг и кадры":"Кадры","Экспериментальные функции":"Технологии","Игра и пути":"Игра","Дополнительно":"Ещё"};
    tabs.replaceChildren(...list.map(([name],i)=>h("button",{type:"button",title:name,"aria-label":name,"aria-pressed":String(tab===i),
      onclick:()=>{tab=i;render();}},
      h("span",{class:"tab-long"},name),h("span",{class:"tab-short"},short[name]||name))));
    const v=data.values;
    const [tabName,keys,group]=list[tab];
    body.replaceChildren();
    if(group==="experimental") body.append(ui.banner({kind:"warn",title:"Экспериментальные функции",
      text:"Выключены по умолчанию и не проверены замерами. Каждая доступна, только если её объявляет активный рантайм. Если игра с ними не стартует — «Безопасный запуск» выключит их на один раз, ничего не меняя в настройках.",
      actions:ui.button({label:"Безопасный запуск",size:"s",onClick:()=>safeStart(api,ui)})}));
    for(const key of keys) {
      if(!data.choices[key]?.length)continue;
      let [name,note]=labels[key];
      const lost=gone[key]||{}, options=data.choices[key].filter(x=>!lost[x]||x===v[key]), disabled=(key==="preset" && v.upscaler!=="dlss") ||
        (["scale","sharp"].includes(key) && v.upscaler==="off");
      if (key==="scale" && !disabled && !gone.output[v.output]) {
        note+=" Примерно "+v.output.split("x").map(n=>Math.round(+n*+v.scale/16)*16).join(" × ")+" пикселей.";
      }
      if (lost[v[key]]) note="Размера "+v[key].replace("x"," × ")+" нет ни у одного рантайма Cognac: игра запустится со своим размером. Ближайший из доступных — "+lost[v[key]]+".";
      if (key==="sharp" && v.detail==="1") note+=" Сейчас включён фильтр City Detail: резкость почти не действует.";
      // Two sharpening filters read the same number differently (RCAS 1 is about NIS 0.4). When the number held was
      // made for the other filter the matching one is OFFERED here; it is set only by this button.
      if (key==="sharp" && data.sharp_note) note+=" "+data.sharp_note;
      const offer=key==="sharp"&&!disabled?data.sharp_offer:null;
      const extra=key==="profile"&&data.profile_notes&&data.profile_notes["metro-plus"]?h("small",{},data.profile_notes["metro-plus"]):
        offer?h("small",{class:"ve-missing"},offer.text+" ",ui.button({label:offer.label,size:"s",onClick:()=>save({sharp:offer.value})})):null;
      const control=options.join("")==="01"?ui.toggle({checked:v[key]==="1",disabled,ariaLabel:name,
        onChange:value=>save({[key]:value?"1":"0"})}):["sharp","scale"].includes(key)?
        ui.slider({min:0,max:options.length-1,step:1,value:options.indexOf(v[key]),ariaLabel:name,disabled,
          format:i=>key==="scale"?Math.round(100*Number(options[i]))+" %":options[i],onChange:i=>save({[key]:options[i]})}):
        ui.select({ariaLabel:name,value:v[key],disabled,options:options.map(x=>({value:x,label:valueName(key,options,x)})),
          onChange:x=>save({[key]:x})});
      const resetOne=()=>save({[key]:data.defaults[key]});
      const reset=ui.iconButton({label:"Сбросить · "+name,icon:"undo",size:"s",disabled:v[key]===data.defaults[key],onClick:resetOne});
      const row=field(h,name,note,h("div",{class:"param-controls"},control,reset),extra);
      row.dataset.param=key;
      const copy=row.querySelector(".ve-copy"), description=copy.querySelector("small");
      if(description&&note){
        const hint=h("button",{type:"button",class:"setting-info",title:note,"aria-label":"Подробнее · "+name,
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
          ui.button({label:"Сбросить параметр",size:"s",icon:"undo",disabled:reset.disabled,onClick:()=>{menu.hidePopover();return resetOne();}}),
          ui.button({label:"Открыть историю",size:"s",icon:"history",onClick:()=>{menu.hidePopover();return history();}}));
        menu.ontoggle=e=>{if(e.newState==="closed")menu.remove();};
        document.body.append(menu);menu.showPopover();menu.querySelector("button:enabled")?.focus();
      };
      body.append(row);
    }
    // The optional switches of this tab. Weather and time of day are not drawn at all while the runtime has no such
    // selector: one honest line says so, nothing looks as if it worked.
    const rows=data.optional.filter(r=>r.group===group&&visible(r));
    let noWorld=false;
    for(const row of rows) {
      if((row.key==="weather"||row.key==="time")&&!row.available){noWorld=true;continue;}
      if(row.key==="fg_gen"&&v.fg==="off")continue;
      body.append(optionalRow(h,ui,row,v,save));
      if(row.key==="fg"&&v.fg!=="off") body.append(field(h,"Базовый и выходной FPS",
        "Базовый FPS — кадры самой игры: его показывает «Мониторинг». Выходной FPS с генерацией "+v.fg.replace("x","×")+" — базовый, умноженный на "+v.fg.replace("x","")+": это расчёт, а не замер.",
        h("span",{class:"ve-flag note"},"не замер")));
    }
    if(noWorld) body.append(field(h,"Погода и время суток","В этом рантайме нет выбора погоды и времени.",h("span",{class:"ve-flag note"},"нет в рантайме")));
    if (group==="picture"&&advanced()) body.append(field(h,"Меню F10 в игре","Изменения в F10 действуют до выхода из игры: каждый запуск из лаунчера начинается с настроек, выбранных здесь. Строку, которой нужен перезапуск, проверяйте кнопкой «Перезапустить игру» в самом F10 — выбор сохранится до выхода.",h("span",{class:"ve-flag note"},"на один сеанс")));
    if (tabName==="Игра и пути") body.append(field(h,"Игра",data.game||"Папка не выбрана",ui.button({label:"Настройки",onClick:()=>ctx.go("settings")})),
      field(h,"Рантайм",data.root,ui.button({label:"Компоненты",onClick:()=>ctx.go("components")})));
  }
  function navigate(){
    const key=ctx.route()[0];
    tab=Math.max(0,shown().findIndex(([,keys])=>keys.includes(key)));
    render();
    requestAnimationFrame(()=>{
      if(ctx.signal.aborted)return;
      if(key==="history"){ctx.setRoute([]);history().catch(ui.report);return;}
      const row=Array.from(body.children).find(r=>r.dataset.param===key&&key);
      if(row){row.scrollIntoView({block:"center"});row.querySelector(".param-controls button,.param-controls input")?.focus({preventScroll:true});}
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
      if(await ui.confirm({title:"Применить рекомендуемые настройки?",text:(advice.label||"Рекомендация")+
        (advice.measured?" — значения измерены на эталонном ПК.":" — отправная точка, замеров для этой карты нет.")+
        " Настройки Windows не изменятся.",items:info.changes.map(c=>c.label+": "+c.old+" → "+c.new),confirmLabel:"Применить"})){
        await api.post(path,info.recommended);ctx.toast("Настройки сохранены","ok");await load(false);
      }
    };
    const pick=info.adapters.length>1?h("select",{"aria-label":"Видеокарта для расчёта",
      onchange:async e=>{await api.post("/api/hardware/pc/select",{adapter:e.target.value});await load(false);}},
      info.adapters.map(a=>h("option",{value:a.id,selected:a.id===info.selected},a.name+" · "+a.kind_name+(a.vram_gb?" · "+a.vram_gb+" ГБ":"")))):null;
    el.replaceChildren(...[
      info.fixture?ui.banner({kind:"info",title:"Тестовые данные оборудования",text:info.fixture.note+": "+info.fixture.title}):null,
      advice.prompt?ui.banner({kind:"warn",title:advice.label,text:advice.prompt,
        actions:ui.button({label:"Подбор настроек",size:"s",onClick:()=>ctx.go("tuning")})}):null,
      h("section",{class:"ve-panel"},
      h("div",{class:"ve-head"},h("strong","Проверка Cognac"),
        h("span",{class:"ve-flag "+(n?"warn":"")},n?"Требуют внимания · "+n:"Всё в порядке"),
        ui.button({label:"Обновить данные",icon:"refresh",size:"s",onClick:()=>load(true)}),
        ui.button({label:"Подбор настроек",size:"s",onClick:()=>ctx.go("tuning")}),
        info.changes.length?ui.button({label:advice.label||"Рекомендация",kind:"primary",size:"s",onClick:apply}):
          h("span",{class:"ve-flag"},(advice.label||"Рекомендация")+" · уже применено")),
      pick?field(h,"Видеокарта для расчёта","В системе несколько видеоадаптеров. Рантайм сам берёт тот, который Windows считает высокопроизводительным; здесь выбирается, для какого подбирать настройки.",pick):null,
      info.checks.map(c=>field(h,c.label,c.text,h("span",{class:"ve-flag "+c.state},
        {ok:"Готово",note:"Инфо",warn:"Проверить"}[c.state]))))].filter(Boolean));
  }
  await load(false);
}

// The update banner and the update centre live in updates.js (signed manifests, launcher and runtime); this name is
// kept for app.js and for pages written against launcher 1.3.
export { autoUpdate } from "./updates.js";
