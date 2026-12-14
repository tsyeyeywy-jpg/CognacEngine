import { autoUpdate } from "../victoria.js";
export default {
  id: "components", title: "Компоненты", icon: "package", order: 15,
  async mount(el, ctx) {
    const {api,ui}=ctx,{h}=ui;
    const host=h("div"),message=h("small",{"aria-live":"polite"});
    el.append(ui.pageHeader({title:"Компоненты",subtitle:"Библиотеки VictoriaEngine · проверка целостности по SHA-256"}),
      h("section",{class:"ve-panel ve-head"},h("strong","Обновления лаунчера"),message,
        ui.button({label:"Проверить GitHub",size:"s",onClick:async()=>{
          message.textContent="Проверяем…";
          try {message.textContent=await autoUpdate(document.getElementById("main"),api,ui,true);}
          catch(e){message.textContent="Проверка не удалась";throw e;}
        }})),host);
    async function load(){
      host.replaceChildren(ui.skeleton({height:"14rem"}));
      draw(await api.get("/api/components/list",null,{signal:ctx.signal}));
    }
    function open(id){return api.post("/api/components/open",{id});}
    async function install(id,local,names){
      if(!local && !await ui.confirm({title:"Установить компоненты?",text:"Файлы будут загружены из источников разработчиков и проверены по SHA-256. Заменяемые файлы сохранятся в backup. Модули INT8 и MFG сторонние.",items:names,confirmLabel:"Установить"}))return;
      host.inert=true;
      message.textContent=local?"Проверка файлов…":"Загрузка и проверка файлов…";
      try{draw(await api.post("/api/components/install",{id,import:local}));message.textContent="Проверка завершена";}
      catch(e){message.textContent=e.message;throw e;}
      finally{host.inert=false;}
    }
    function draw({root,items,catalog}){
      if(!root){
        host.replaceChildren(ui.banner({kind:"info",title:"Выберите сборку VictoriaEngine",
          text:"Укажите папку с victoria-runtime.json в настройках или поместите содержимое сборки в runtime рядом с лаунчером.",
          actions:ui.button({label:"Выбрать сборку",onClick:()=>ctx.go("settings")})}),
          h("section",{class:"ve-panel"},catalog.map(item=>h("div",{class:"ve-row"},
            h("div",{class:"ve-copy"},h("strong",item.title),h("small",item.description))))));
        return;
      }
      const needed=items.filter(x=>x.missing.length&&!x.changed.length);
      const head=h("div",{class:"ve-head"},h("div",{class:"ve-copy"},h("strong",
        "Проверено "+items.filter(x=>x.ok).length+" из "+items.length),h("small",{class:"mono selectable"},root)),
        ui.button({label:"Перепроверить",icon:"refresh",size:"s",onClick:load}),
        ui.button({label:"Папка",icon:"folder",size:"s",onClick:()=>open("")}),
        ui.button({label:"Установить недостающие ("+needed.length+")",disabled:!needed.length,kind:"primary",size:"s",
          onClick:()=>install("missing",false,needed.map(x=>x.title))}));
      host.replaceChildren(h("section",{class:"ve-panel"},head,items.map(x=>h("div",{class:"ve-row ve-component"},
        h("div",{class:"ve-copy"},h("strong",x.title),x.optional?h("span",{class:"ve-tag"},"Дополнительно"):null,
          h("small",x.description),x.missing.length?h("small",{class:"ve-missing"},"Отсутствуют "+x.missing.join(", ")):null,
          x.changed.length?h("small",{class:"ve-missing"},"Другая версия или хеш · "+x.changed.join(", ")):null),
        h("div",{class:"ve-actions"},h("span",{class:"ve-flag "+(x.ok?"":"warn")},x.ok?"Проверено":x.changed.length?"Отличается":"Неполный"),
          !x.ok?ui.button({label:x.changed.length?"Заменить":"Установить",kind:"primary",size:"s",onClick:()=>install(x.id,false,[x.title])}):null,
          ui.button({label:"Импорт",size:"s",onClick:()=>install(x.id,true,[x.title])}),
          ui.button({label:"Папка",size:"s",icon:"folder",onClick:()=>open(x.id)}))))));
    }
    await load();
  }
};
