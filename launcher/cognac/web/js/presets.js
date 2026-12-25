import {lang} from "./i18n.js";

export const words=(en,ru)=>lang==="ru"?ru:en;
export const consoles={
  "series-s":{name:"Xbox Series S",output:"1920x1080",scale:"0.667",memory:6,render:"1280 × 720",mode:words("Performance","Скорость")},
  "series-x":{name:"Xbox Series X",output:"2560x1440",scale:"0.667",memory:7.5,render:"1712 × 960",mode:words("Balanced","Баланс")},
  "ps5-pro":{name:"PS5 Pro",output:"2560x1440",scale:"1",memory:12,render:"2560 × 1440",mode:words("Ultra","Максимум")}
};
export const consoleArt=(h,id)=>consoles[id]?h("span",{class:"console-art",dataset:{console:id},"aria-hidden":"true"}):null;
export const platform=id=>id==="ps5-pro"?"playstation":"xbox";
export function linkDisplay(value){
  try{
    if(value!==undefined)localStorage.setItem("ce.linkDisplay",String(value));
    return localStorage.getItem("ce.linkDisplay")!=="false";
  }catch{return value??true;}
}

// Only use the runtime's own choices and verified scaler. Never change frame generation with a preset.
export function consolePatch(data,id,linked){
  if(!data.active||!data.choices.console.includes(id))return null;
  const patch={console:id};
  if(!data.choices.profile.includes("console"))return patch;
  patch.profile="console";
  if(!linked||!consoles[id])return patch;
  const {output,scale}=consoles[id];
  Object.assign(patch,{output,scale,upscaler:data.preset_scaler,af:"16x"});
  return Object.entries(patch).every(([k,v])=>data.choices[k]?.includes(v))?patch:null;
}

export function consolePicker(ctx,data,save,pc){
  const {ui,icon,go}=ctx,{h}=ui;
  const v=data.values||{};
  const preview=!data.active||!ctx.state().app.can_run||ctx.state().app.isolated;
  const keys=Object.keys(consoles).filter(k=>!data.active||data.choices.console.includes(k));
  const slots=h("div",{class:"console-list"});
  const current=pc?.adapter?.vram_gb;
  const title=words("Console presets","Профили консолей");
  const link=ui.toggle({label:words("Link resolution and scale","Менять разрешение и масштаб"),
    checked:linkDisplay(),onChange:on=>{linkDisplay(on);draw();}});
  async function compare(){
    const gb=words("GiB","ГиБ");
    const summary=current>0?pc.adapter.name+" · "+current.toLocaleString(lang)+" "+gb+" VRAM":
      words("Video memory is unknown","Видеопамять не определена");
    const items=keys.map(k=>{
      const {name,memory,render,output,mode}=consoles[k];
      const gap=current>0?current-memory:null;
      const guidance=gap===null?words("No GPU data","Нет данных о GPU"):gap<0?
        words("Below target by ","Ниже ориентира на ")+Math.abs(gap).toLocaleString(lang)+" "+gb:
        words("Meets the target","В пределах ориентира");
      const selected=k===v.console;
      return h("button",{type:"button",class:"profile-choice",dataset:{model:k},"aria-pressed":String(selected),onclick:()=>dialog.close(k)},
        consoleArt(h,k),h("b",{},icon(platform(k)),name),
        h("span",{},mode),h("small",{},words("Internal render","Внутренний рендер")),h("strong",{},render),
        h("small",{},words("Output","На экране")),h("strong",{},output.replace("x"," × ")),
        h("small",{},words("Suggested VRAM","Ориентир VRAM")),h("strong",{},memory.toLocaleString(lang)+" "+gb),
        h("span",{class:gap===null?"unknown":gap<0?"under":"within"},icon(gap===null?"info":gap<0?"alert":"check-circle"),guidance),
        h("span",{class:"profile-select"},preview?words("View","Подробнее"):words("Apply","Применить"),icon("arrow-right")));
    });
    const dialog=ui.modal({class:"profile-dialog",title:words("Compare console presets","Сравнение профилей"),
      body:h("div",{class:"profile-review"},h("strong",{},summary),h("div",{class:"profile-choices"},items),
        h("p",{},words("VRAM figures are estimates. ","Объём VRAM указан ориентировочно. ")+
          (linkDisplay()&&data.choices?.profile.includes("console")?
           words("The selected preset will set the output and render scale.","При выборе изменятся разрешение и масштаб рендера."):
           words("Your display settings will stay unchanged.","Настройки экрана останутся прежними.")))),
      actions:[{label:words("Close","Закрыть")}]});
    const pick=await dialog.open();
    if(keys.includes(pick)&&slots.isConnected)slots.querySelector('[data-model="'+pick+'"]')?.click();
  }
  function draw(){
    slots.replaceChildren(...keys.map(k=>{
      const {mode,name,memory,render,output}=consoles[k];
      const shortage=current>0&&current<memory;
      const patch=consolePatch(data,k,linkDisplay());
      const desc=render+" → "+output.replace("x"," × ");
      const hint=words("Suggested VRAM","Ориентир VRAM")+" · "+memory+" "+words("GiB","ГиБ");
      const chosen=k===v.console;
      async function choose(){
        if(preview){
          const result=await ui.modal({title:name,body:h("div",{class:"console-preview"},consoleArt(h,k),
            h("strong",{},desc),h("span",{},hint),
            h("p",{},data.active?words("Settings are read-only in preview.","В режиме просмотра настройки доступны только для чтения."):
              words("Select a compatible City build to apply this preset.","Для применения профиля выберите совместимую сборку City."))),
            actions:[{label:words("Close","Закрыть")},{label:words("Versions","Версии"),kind:"primary",value:true}]}).open();
          if(result)go("releases");
          return;
        }
        if(!patch){
          const confirmed=await ui.confirm({title:name,text:words(
            "The full preset needs a verified upscaler and a supported output. Apply detail only and keep your display settings?",
            "Для комплекта нужен проверенный апскейлер и доступное разрешение. Применить только детализацию и оставить настройки экрана?"),
            confirmLabel:words("Apply detail","Применить детализацию")});
          if(!confirmed)return;
        }
        await save(patch||consolePatch(data,k,false));
      }
      return h("button",{class:"console-card",type:"button",dataset:{model:k},"aria-pressed":String(chosen),
        title:desc+" · "+hint,onclick:()=>choose().catch(ui.report)},
        icon(platform(k),{class:"console-watermark"}),consoleArt(h,k),h("span",{class:"console-copy"},
          h("b",{},icon(platform(k)),name),
          h("span",{},mode,h("i"),output.split("x")[1]+"p"),
          h("small",{class:shortage?"low":""},shortage?icon("alert"):icon("memory"),memory.toLocaleString(lang)+" "+words("GiB VRAM","ГиБ VRAM"))),
        h("span",{class:"console-radio"},chosen?icon("check"):null));
    }));
  }
  draw();
  if(!keys.length)return null;
  return h("section",{class:"console-picker","aria-label":title},
    h("div",{class:"block-head"},h("h2",{},icon("gamepad"),title,
        keys.length>1?ui.button({label:words("Compare","Сравнить"),icon:"layers",kind:"ghost",size:"s",class:"compare-action",onClick:compare}):null),
      data.choices?.profile.includes("console")&&!preview?link:h("small",{},words("Preset preview","Просмотр профилей"))),
    slots);
}
