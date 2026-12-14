const path = "/api/runtimes/cognac";
const groups = [
  ["Графика", ["profile","console","mode","output","hdr","tearing","vsync","cap","pacing","af"]],
  ["Апскейлинг и кадры", ["upscaler","scale","preset","sharp","fg"]],
  ["Управление", ["controls","prompts","triggers"]],
  ["Игра и пути", ["intro","mods"]],
  ["Дополнительно", ["mips","warm"]]
];
const labels = {
  profile:["Профиль графики","Metro сохраняет масштаб 0,667 и фильтрацию 16×, снижает нагрузку от теней, воды и света. С DLSS используются пресет K и фильтр одиночных бликов. В «Качестве» действуют стандартные эффекты игры."],
  console:["Профиль консоли","Series S использует меньше памяти. Series X повышает нагрузку."],
  mode:["Окно игры","Разворачивать на весь экран или открывать в отдельном окне."],
  output:["Разрешение","Размер изображения после апскейлинга, до вывода на монитор."],
  hdr:["HDR10","Для HDR включите этот режим и в Windows."],
  tearing:["Разрешить разрывы кадра","Снижает задержку при поддержке VRR. Отключает VSync."],
  vsync:["Вертикальная синхронизация","Синхронизирует вывод с монитором. Отключает разрывы."],
  cap:["Лимит FPS","Верхняя граница частоты кадров. 25 FPS соответствует 40 мс на кадр."],
  pacing:["Равномерная подача кадров","После задержки движок не пытается догнать пропущенный кадр."],
  af:["Фильтрация текстур","Чёткость дорог и фасадов, видимых под углом."],
  upscaler:["Масштабирование","Для RTX 3060 подходит DLSS. При отключении используется метод игры."],
  scale:["Масштаб рендера","Чем больше доля, тем больше деталей и нагрузка на GPU."],
  sharp:["Резкость","Слишком высокая резкость усиливает рябь мелких деталей."],
  preset:["Модель DLSS","K используется по умолчанию на RTX 20 и 30."],
  fg:["Генерация кадров FSR","Вставляет промежуточный кадр. Для замера реального FPS оставьте выключенной."],
  controls:["Устройство ввода","Выбор между клавиатурой и геймпадом."],
  prompts:["Подсказки кнопок","Вид подсказок в игре."],
  triggers:["Адаптивные триггеры","Для совместимых контроллеров DualSense."],
  mods:["Моды","Загрузка модов рантайма при старте игры."],
  intro:["Заставка","Показывать вступительное видео."],
  mips:["Кэш текстур, МиБ","Верхний предел для сохранённых уровней детализации текстур."],
  warm:["Прогрев по индексу","Повторное использование списка известных пайплайнов."]
};
const pretty = {"series-s":"Series S","series-x":"Series X",metro:"Город · Metro",clear:"City Clear",quality:"Качество",balanced:"Баланс",
  performance:"Производительность",stable25:"Стабильные 25 FPS",city:"City (прежний)",classic:"Classic (прежний)",
  windowed:"В окне",borderless:"Без рамки",auto:"Авто",mnk:"Клавиатура",pad:"Геймпад",
  keys:"Клавиши",xbox:"Xbox",playstation:"PlayStation",off:"Выкл",dlss:"DLSS",fsr:"FSR","2x":"2×"};
const field = (h,label,note,control) => h("div",{class:"ve-row"},
  h("div",{class:"ve-copy"},h("strong",label),h("small",note)),control);

export async function options(el,ctx) {
  const {ui,api}=ctx, {h}=ui;
  let data=await api.get(path,null,{signal:ctx.signal});
  if (!data.active) return false;
  let tab=0;
  const feedback=h("span",{class:"ve-flag","aria-live":"polite"},"Автосохранение");
  const body=h("div"), tabs=h("div",{class:"ve-tabs"});
  const wrapper=h("section",{class:"ve-panel"},
    h("div",{class:"ve-head"},h("strong","Cognac"),feedback,
      ui.button({label:"Сбросить вкладку",size:"s",onClick:()=>save(Object.fromEntries(
        groups[tab][1].map(k=>[k,data.defaults[k]])))})),tabs,body);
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
    finally {busy=false;wrapper.inert=false;render();}
  }
  function render() {
    tabs.replaceChildren(...groups.map(([name],i)=>h("button",{type:"button","aria-pressed":String(tab===i),
      onclick:()=>{tab=i;render();}},name)));
    const v=data.values;
    body.replaceChildren();
    for(const key of groups[tab][1]) {
      let [name,note]=labels[key];
      const list=data.choices[key], disabled=(key==="preset" && v.upscaler!=="dlss") ||
        (["scale","sharp","fg"].includes(key) && v.upscaler==="off");
      const prettyValue=x=>list.join("")==="01"?(x==="1"?"Вкл":"Выкл"):pretty[x]||x;
      if (key==="scale" && !disabled) {
        note+=" Примерно "+v.output.split("x").map(n=>Math.round(+n*+v.scale/16)*16).join(" × ")+" пикселей.";
      }
      const control=list.length<=3?h("div",{class:"ve-segments"},list.map(x=>h("button",{
        type:"button",disabled,"aria-label":name+" · "+prettyValue(x),"aria-pressed":String(x===v[key]),
        onclick:()=>save({[key]:x})},prettyValue(x)))):h("select",{"aria-label":name,disabled,
        onchange:e=>save({[key]:e.target.value})},list.map(x=>h("option",{value:x,selected:x===v[key]},prettyValue(x))));
      body.append(field(h,name,note,control));
    }
    if (tab===3) body.append(field(h,"Игра",data.game||"Папка не выбрана",ui.button({label:"Настройки",onClick:()=>ctx.go("settings")})),
      field(h,"Рантайм",data.root,ui.button({label:"Компоненты",onClick:()=>ctx.go("components")})));
  }
  render(); return true;
}

export async function pc(el,ctx) {
  const {api,ui}=ctx, {h}=ui;
  async function load(refresh) {
    el.replaceChildren(ui.skeleton({height:"9rem"}));
    const info=await api.get("/api/runtimes/pc",refresh?{refresh:1}:null,{signal:ctx.signal});
    if(!info.active){el.replaceChildren();return;}
    const n=info.checks.filter(c=>c.state==="warn").length;
    const apply=async()=>{
      if(await ui.confirm({title:"Применить профиль RTX 3060?",text:"Series S, 1080p, City Clear: DLSS 0,667 (1280×720 → 1080p), 16× и прогрев кэша. Настройки Windows не изменятся.",confirmLabel:"Применить"})){
        await api.post(path,info.recommended);ctx.toast("Профиль сохранён","ok");await load(false);
      }
    };
    el.replaceChildren(h("section",{class:"ve-panel"},
      h("div",{class:"ve-head"},h("strong","Проверка Cognac"),
        h("span",{class:"ve-flag "+(n?"warn":"")},n?"Требуют внимания · "+n:"Всё в порядке"),
        ui.button({label:"Перепроверить",icon:"refresh",size:"s",onClick:()=>load(true)}),
        Object.keys(info.recommended).length?ui.button({label:"Профиль RTX 3060",kind:"primary",size:"s",onClick:apply}):null),
      info.checks.map(c=>field(h,c.label,c.text,h("span",{class:"ve-flag "+c.state},
        {ok:"Готово",note:"Инфо",warn:"Проверить"}[c.state])))));
  }
  await load(false);
}

// The update banner and the update centre live in updates.js (signed manifests, launcher and runtime); this name is
// kept for app.js and for pages written against launcher 1.3.
export { autoUpdate } from "./updates.js";
