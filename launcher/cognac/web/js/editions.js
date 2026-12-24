// The selected labels point at a local installation. Do not infer ownership from a folder name.
const route="/api/appearance/editions";

export async function editEdition(ctx,changed){
  const {ui,api,signal}=ctx,{h,button}=ui;
  let saved=await api.get(route,null,{signal});
  if(signal.aborted)return;
  let ultimate=saved.ultimateEdition,vice=saved.viceCityPack;
  const body=h("div",{class:"edition-editor"}),fields=h("div",{class:"edition-fields"});
  const pathText=h("div",{class:"edition-path selectable"}),actions=h("div",{class:"ve-actions"});
  const note=h("p",{class:"muted"},"Профили меняют папку игры. Права на дополнения проверяются отдельно.");
  const blocked=!ctx.state().app.can_run||ctx.state().app.isolated;
  const key=()=>(ultimate?"ultimate":"standard")+(vice?"-vice":"");
  const control=ui.segmented({block:true,ariaLabel:"Издание",options:[
    {value:"standard",label:"Стандартное"},{value:"ultimate",label:"Ultimate Edition"}],
    value:ultimate?"ultimate":"standard",onChange:v=>{ultimate=v==="ultimate";paint();}});
  const pack=ui.toggle({checked:vice,ariaLabel:"Vice City Pack",onChange:v=>{vice=v;paint();}});
  const mode=h("div",{class:"edition-mode"},h("div",{class:"ve-copy"},h("strong",{},"Vice City Pack"),
    h("small",{},"Отдельный профиль для набора «Вайс-Сити»")),pack);
  function paint(){
    const dir=saved.folders[key()];
    pathText.replaceChildren(h("strong",{},dir?"Папка профиля":"Папка не привязана"),
      h("span",{},dir||"До привязки папка запуска останется прежней."));
    actions.replaceChildren(...[
      button({label:"Выбрать папку",icon:"folder",size:"s",disabled:blocked,onClick:()=>save("pick")}),
      saved.current&&dir!==saved.current?button({label:"Использовать текущую",size:"s",disabled:blocked,onClick:()=>save("current")}):null,
      dir?button({label:"Отвязать",kind:"ghost",size:"s",disabled:blocked,onClick:()=>save("unbind")}):null].filter(Boolean));
  }
  fields.append(control,mode,pathText,actions);
  const profiles=h("details",{class:"extras"},h("summary",{},"Профили папок игры"),fields,note);
  const store=h("section",{class:"edition-store"});
  function renderStore(){
    const state=saved.store;
    profiles.open=!state.available;
    const info=state.available?state.identity?"При запуске City проверит права в Microsoft Store. В игре доступны только подтверждённые дополнения.":
      "Лаунчер запущен вне пакета Microsoft Store. В этой установке City не может подтвердить лицензии. Выбор сохранится для запуска с доступом к магазину.":
      "Для проверки лицензий требуется City 1.4.0.3 или новее.";
    store.replaceChildren(h("div",{class:"ve-copy"},h("strong",{},"Дополнения при запуске"),
      h("small",{class:state.identity?"":"ve-missing"},info)));
    for(const [key,name] of [["ultimateEdition","Ultimate Edition"],["viceCityPack","Набор «Вайс-Сити»"]]){
      const sw=ui.toggle({checked:state[key],disabled:blocked||!state.available,ariaLabel:"Запрашивать · "+name,onChange:async on=>{
        store.inert=true;
        try{
          saved=await api.post(route,{action:"store",root:state.root,
            ultimateEdition:state.ultimateEdition,viceCityPack:state.viceCityPack,[key]:on});
          if(!signal.aborted){renderStore();ctx.toast(on?"Запрос сохранён. Нужна действующая лицензия.":"Запрос отключён.","ok");}
        }finally{store.inert=false;}
      }});
      store.append(h("div",{class:"ve-row"},h("div",{class:"ve-copy"},h("strong",{},name),
        h("small",{},state[key]?state.identity?"Проверять при запуске":"Запрос включён · права не подтверждены":"Выкл")),sw));
    }
  }
  renderStore();
  body.append(store,profiles);
  let pending=false;
  async function save(action){
    if(pending||blocked)return false;
    pending=true;fields.inert=true;
    try{
      const answer=await api.post(route,{action,ultimateEdition:ultimate,viceCityPack:vice});
      if(answer.cancelled)return false;
      saved=answer;
      if(signal.aborted)return true;
      if(action==="select")dialog.close(true);
      else paint();
      ctx.toast(action==="unbind"?"Папка отвязана":action==="select"?"Профиль сохранён":"Папка профиля сохранена","ok");
      await ctx.refresh();
      await changed(saved);
      return true;
    }finally{pending=false;fields.inert=false;}
  }
  paint();
  if(!blocked)fields.append(button({label:"Выбрать профиль",size:"s",onClick:()=>save("select")}));
  const dialog=ui.modal({title:"Издания и наборы",icon:"package",body,class:"edition-modal",
    actions:[{label:"Готово",kind:"primary"}]});
  const close=()=>dialog.close();
  signal.addEventListener("abort",close,{once:true});
  try{await dialog.open();}finally{signal.removeEventListener("abort",close);}
}

export function editionLabel(data){
  if(!data||(!data.ultimateEdition&&!data.viceCityPack))return "Издания и наборы";
  return "Профиль · "+[data.ultimateEdition?"Ultimate Edition":"",data.viceCityPack?"Vice City Pack":""].filter(Boolean).join(" + ");
}
