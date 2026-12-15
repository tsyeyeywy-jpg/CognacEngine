import { updateCentre } from "../updates.js";
export default {
  id: "components", title: "Компоненты", icon: "package", order: 15,
  async mount(el, ctx) {
    const {api,ui}=ctx,{h}=ui;
    const host=h("div"),message=h("small",{"aria-live":"polite"});
    const extra=h("div"),checked=h("small",{"aria-live":"polite"});
    el.append(ui.pageHeader({title:"Компоненты",subtitle:"Библиотеки Cognac · проверка целостности по SHA-256"}));
    const stopCentre=updateCentre(el,ctx);
    ctx.signal?.addEventListener("abort",stopCentre,{once:true});
    el.append(h("section",{class:"ve-panel ve-head"},h("strong","Компоненты рантайма"),message),host,
      h("section",{class:"ve-panel ve-head"},h("strong","Экспериментальные функции"),checked),extra);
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
        host.replaceChildren(ui.banner({kind:"info",title:"Выберите сборку Cognac",
          text:"Укажите папку с cognac-runtime.json в настройках или поместите содержимое сборки в runtime рядом с лаунчером.",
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
    // The experimental features: Reflex 2 Frame Warp and DLSS 5 Neural Rendering. Each needs a file Cognac may not
    // redistribute, which the player imports. The backend writes every line; nothing is switched on from here.
    const told={frame_warp:h("small",{"aria-live":"polite"}),neural:h("small",{"aria-live":"polite"})};
    const flag=(state,text)=>h("span",{class:"ve-flag "+(state==="ok"?"":state==="warn"?"warn":"note")},text);
    const line=(label,text,...tail)=>h("div",{class:"ve-row"},h("div",{class:"ve-copy"},h("strong",label),h("small",text)),tail);
    const fact=c=>line(c.label,c.text,flag(c.state,{ok:"Подходит",warn:"Проверить"}[c.state]||"Инфо"));
    function say(card,text,bad){told[card].textContent=text;told[card].classList.toggle("warn",Boolean(bad));}
    async function loadExtra(again){
      if(!extra.firstChild)extra.replaceChildren(ui.skeleton({height:"14rem"}));
      drawExtra(await api.get("/api/components/experimental",again?{refresh:1}:null,{signal:ctx.signal}));
      if(again){say("frame_warp","");say("neural","");checked.textContent="Проверено в "+new Date().toLocaleTimeString("ru-RU");}
    }
    async function change(card,path,body,text,done){
      extra.inert=true;
      say(card,text);
      try{const data=await api.post(path,body);drawExtra(data);say(card,done(data));}
      catch(e){say(card,e.message,true);throw e;}
      finally{extra.inert=false;}
    }
    const bring=(card,f)=>change(card,"/api/components/import",{id:f.id},"Выберите свой файл "+f.title+" в открывшемся окне…",
      data=>data.cancelled?"Импорт отменён":"Файл проверен и установлен: "+f.path);
    async function drop(card,f){
      if(!await ui.confirm({title:"Удалить "+f.title+"?",text:"Файл будет перемещён в папку backup сборки, а не стёрт: вернуть его можно вручную. Пока файла нет, функция, которой он нужен, не включится.",items:[f.path],danger:true,confirmLabel:"Удалить"}))return;
      await change(card,"/api/components/remove",{id:f.id,confirm:true},"Перемещение файла…",data=>"Файл перемещён в "+data.moved_to);
    }
    function drawExtra(data){
      const {root,pc,frame_warp:warp,neural}=data;
      const about=()=>pc.fixture?line("Оборудование",pc.fixture,flag("warn","Тестовые данные")):
        pc.error?line("Оборудование","Нет данных: "+pc.error,flag("note","Неизвестно")):null;
      const head=name=>h("div",{class:"ve-head"},
        h("div",{class:"ve-copy"},h("strong",data[name].title),h("span",{class:"ve-tag"},"Импорт своего файла"),
          data[name].facts.map(x=>h("small",x)),told[name]),
        flag(data[name].state,data[name].state_text),
        ui.button({label:"Проверить",icon:"refresh",size:"s",onClick:()=>loadExtra(true)}));
      const where=card=>line("Включение",card.enable,ui.button({label:"Графика",size:"s",onClick:()=>ctx.go("graphics")}));
      const file=name=>f=>h("div",{class:"ve-row ve-component"},
        h("div",{class:"ve-copy"},h("strong",f.title),f.tag?h("span",{class:"ve-tag"},f.tag):null,
          h("small",f.description),h("small",f.note),h("small",{class:"mono selectable"},f.spec),
          f.lines.map(x=>h("small",x)),
          f.state==="changed"?h("small",{class:"ve-missing"},f.why?"Файл в папке не принят · "+f.why:"В папке другой файл · SHA-256 "+f.found):null),
        h("div",{class:"ve-actions"},
          flag(f.state==="ok"?"ok":f.state==="changed"||f.state==="link"?"warn":"note",
            {ok:f.sha?"Проверено":"Подпись принята",changed:f.why?"Не принят":"Отличается",missing:"Не установлен",link:"Ссылка"}[f.state]||"Нет сборки"),
          ui.button({label:f.state==="ok"||f.state==="changed"?"Заменить":"Импорт",size:"s",disabled:!root,
            kind:f.mine&&f.state!=="ok"&&data[name].declared?"primary":"secondary",title:root?null:"Сначала выберите сборку Cognac",
            onClick:()=>bring(name,f)}),
          f.state==="ok"||f.state==="changed"?ui.button({label:"Удалить",kind:"danger",size:"s",onClick:()=>drop(name,f)}):null));
      extra.replaceChildren(
        h("section",{class:"ve-panel ve-feature"},head("frame_warp"),about(),warp.files.map(file("frame_warp")),
          warp.checks.map(fact),where(warp),line("Источник и лицензия",warp.credit)),
        h("section",{class:"ve-panel ve-feature"},head("neural"),about(),neural.files.map(file("neural")),
          neural.checks.map(fact),
          h("div",{class:"ve-matrix"},h("strong","Таблица совместимости"),
            h("small","Строка выбирается по архитектуре видеокарты из драйвера, а не по номеру модели. «Не проверено» значит, что работу этой комбинации никто не подтвердил."),
            ui.table({dense:true,caption:"Совместимость DLSS 5 Neural Rendering",rows:neural.matrix,columns:[
              {key:"label",label:"Видеокарта",render:r=>r.current?[r.label,h("span",{class:"ve-tag"},"Этот ПК")]:r.label},
              {key:"backend_text",label:"Бэкенд"},{key:"driver",label:"Драйвер NVIDIA"},
              {key:"state_text",label:"Состояние",render:r=>flag(r.verified?"ok":"note",r.state_text)}]})),
          line("Расход ресурсов",neural.cost,flag("note","Не измерено")),where(neural)));
    }
    const more=loadExtra().catch(e=>{if(!e.aborted)extra.replaceChildren(ui.banner({kind:"bad",title:"Экспериментальные функции",text:e.message}));});
    await load();
    await more;
  }
};
