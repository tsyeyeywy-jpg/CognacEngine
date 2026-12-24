import {LOCALE} from "../i18n.js";
import {switches} from "../cognac.js";

export default {
  id: "components", title: "Компоненты", icon: "package", order: 15,
  async mount(el, ctx) {
    const {api,ui,signal}=ctx,{h,button}=ui;
    const host=h("div",{class:"package-list"}),message=h("span",{role:"status"});
    const progress=h("progress",{max:1,hidden:true,"aria-label":"Установка компонентов"});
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
      h("div",{class:"ve-head"},h("strong",{},"Дополнительные модули"),checked),extra);
    const refresh=button({label:"Проверить",icon:"refresh",size:"s",onClick:()=>load(true)});
    el.append(ui.pageHeader({title:"Компоненты",actions:[
      refresh,button({label:"Загрузки",icon:"download",size:"s",onClick:()=>ctx.go("transfers")})]}),status,host);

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
      else if(fresh&&!working)tell("Проверено в "+new Date().toLocaleTimeString(LOCALE));
    }
    async function watch(job,inline){
      if(watching)return;
      watching=job;lock(true);
      try{
        const result=await ctx.trackJob(job,row=>{
          if(signal.aborted||row.state!=="running")return;
          tell(row.text||"Подготовка пакетов…");
          if(inline)inline.textContent=row.text||"Подготовка пакетов…";
          if(row.total){progress.hidden=false;progress.value=(row.done||0)/row.total;}
        });
        if(signal.aborted)return;
        if(result.state!=="done"){
          const error=result.error||"Установка отменена.";
          tell(error,true);
          if(inline){inline.textContent=error;inline.classList.add("warn");}
          ctx.toast(error,"bad");
        }else{
          const r=result.result||{},n=(r.installed?.length||0)+(r.imported?.length||0),saved=r.cached?.length||0;
          const text=[n?"Установлено · "+n:"",saved?"В библиотеку · "+saved:""].filter(Boolean).join("    /    ")||"Все файлы уже проверены";
          const ready=r.enabled?(r.enabled==="neural"?"DLSS 5":"Frame Warp")+" · включено для следующего запуска":text;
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
      if(repair&&!await ui.confirm({title:"Восстановить "+row.title+"?",text:"Текущие файлы будут сохранены в backup. Лаунчер установит проверенную версию.",items:row.changed,confirmLabel:"Восстановить"}))return;
      lock(true);tell("Проверка локальных файлов и кэша…");
      try{
        const {job}=await api.post("/api/components/setup",{id,root:data.root,repair});
        return await watch(job);
      }catch(e){tell(e.message,true);throw e;}
      finally{lock(false);}
    }
    async function changeMode(row,opt,enabled){
      if(working)throw new Error("Дождитесь окончания установки.");
      const root=data.root;
      const bundle=opt.bundle&&data.items.find(x=>x.id===opt.bundle);
      if(enabled&&(!row.ok||(bundle&&!bundle.ok))){
        const target=bundle&&!bundle.ok?bundle:row;
        if(!await install(target.id,target))throw new Error("Не удалось установить компонент.");
        if(signal.aborted||root!==data.root)throw new Error("Сборка изменилась.");
      }
      lock(true);
      try{
        const result=await api.post("/api/components/toggle",{id:row.id,control:opt.key,enabled,root:data.root});
        if(signal.aborted)return;
        draw(result);
        await Promise.all([refreshControls(),loadExtra()]);
        const tag=row.id+"-"+opt.key;
        host.querySelector('[data-switch="'+tag+'"] button')?.focus({preventScroll:true});
        const extra=opt.bundle?enabled?" Для RTX 30 включена генерация 2× с MFG-Unlocker.":" Генерация и MFG-Unlocker выключены.":
          opt.key==="upscaler"&&!enabled?" Генерация кадров также выключена.":"";
        tell("Настройки сохранены для следующего запуска."+extra);
        await ctx.refresh();
      }catch(e){tell(e.message,true);throw e;}
      finally{lock(false);}
    }
    async function startup(enabled){
      await api.post("/api/components/setup",{id:"auto",root:data.root,enabled});
      data.auto=enabled;
      tell(enabled?"При запуске лаунчер установит недостающие файлы выбранного профиля.":"Автоустановка нужных файлов выключена.");
    }
    function open(id){return api.post("/api/components/open",{id});}
    function draw(next){
      data=next;
      const {root,items,catalog,backup}=data;
      if(!root){
        host.replaceChildren(ui.banner({kind:"info",title:"Выберите сборку Cognac",
          text:"Укажите папку с cognac-runtime.json в настройках или поместите сборку в runtime рядом с лаунчером.",
          actions:button({label:"Выбрать сборку",onClick:()=>ctx.go("settings")})}),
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
          h("div",{class:"ve-copy"},h("strong",{},"Готово для сборки · "+ready+" из "+supported.length),
            h("small",{},"Включая модули для вашей видеокарты. Прочие пакеты сохраняются в библиотеку.")),
          button({label:"Установить всё",kind:"primary",size:"s",icon:"download",
            disabled:unavailable,onClick:()=>install("all")})),
        h("div",{class:"setup-options"},
          ui.toggle({label:"Автоустановка нужных файлов",checked:data.auto,disabled:unavailable,onChange:startup}),
          need.length?button({label:"Только для сборки",size:"s",kind:"ghost",disabled:unavailable,onClick:()=>install("compatible")}):null,
          button({label:"Папка",kind:"ghost",icon:"folder",size:"s",onClick:()=>open("")})));
      if(unavailable)setup.append(h("p",{class:"muted"},disabled?"Просмотр без установки и изменения настроек.":"Перезапустите лаунчер для запуска очереди."));
      function line(x){
        const changed=Boolean(x.changed.length),inLibrary=!x.compatible&&!x.ok&&x.library&&!changed;
        const state=changed?"Изменён":x.ok?x.compatible?"Установлен":"Есть в папке":inLibrary?"В библиотеке":x.cached?"В кэше":x.compatible?"Отсутствует":"Вне сборки";
        const label=changed&&x.compatible?"Восстановить":x.ok?"Переустановить":x.compatible?"Установить":"В библиотеку";
        const title=x.compatible?"Подготовить и установить "+x.title:"Установить в отдельную библиотеку без подключения к текущей сборке";
        const controls=h("div",{class:"package-actions"});
        const action=()=>button({size:"s",kind:x.ok?"secondary":x.compatible?"primary":"secondary",icon:x.ok?"refresh":"download",
          label,ariaLabel:label+" · "+x.title,disabled:unavailable,title,onClick:()=>{
            const target=(!changed&&!x.ok&&x.switches[0]?.bundle&&items.find(y=>y.id===x.switches[0].bundle&&!y.ok))||x;
            return install(target.id,target);
          }});
        if(inLibrary)controls.append(quick("Папка","folder",()=>api.post("/api/components/library",{id:x.id})));
        else if(!x.ok&&(x.compatible||!changed))controls.append(action());
        if(x.compatible&&!x.switches.length&&x.ok)controls.append(h("small",{class:"muted"},x.id==="mfg"?data.items.find(i=>i.id==="sl")?.switches[0]?.on?"Вкл":"Выкл":x.required?"Обязательный":"Автоматически"));
        if(x.compatible)for(const opt of x.switches){
          const sw=ui.toggle({checked:opt.on,disabled:disabled||(!opt.on&&(!!opt.blocked||(!x.ok&&(unavailable||changed)))),ariaLabel:x.title+" · "+opt.label,onChange:on=>changeMode(x,opt,on)});
          const hint=opt.blocked||(!x.ok?"При включении компонент установится автоматически.":opt.key==="frames"?"FSR 2×. Если масштабирование выключено, включится FSR.":opt.key==="upscaler"?"Включение меняет метод масштабирования. Выключение отключит генерацию кадров.":opt.label);
          controls.append(h("label",{class:"component-switch","data-switch":x.id+"-"+opt.key,title:hint},
            h("span",{},opt.key==="frames"?"Генерация 2×":x.switches.length>1?"Масштаб":opt.on?"Вкл":"Выкл"),sw));
        }
        const detail=h("div",{class:"package-detail selectable",id:"details-"+x.id,hidden:!opened.has(x.id)},
          h("p",{},x.description),
          !x.compatible?h("p",{},"В этой сборке нет поддержки функции. Лаунчер не будет загружать этот модуль при запуске игры."):null,
          h("p",{},"Версия каталога · "+x.version+"   /   На диске · "+(x.size||x.library_size?ctx.fmt.bytes(x.size||x.library_size):"—")+
            (x.updated||x.library_updated?"   /   "+new Date((x.updated||x.library_updated)*1000).toLocaleDateString():"")),
          h("p",{},"Зависимости · "+(x.dependencies.map(k=>titles[k]).join(", ")||"нет")+"   /   Подпись · "+(x.signers.join(", ")||(x.invalid.length?"недействительна":"нет данных"))),
          h("p",{},x.url),x.missing.length&&x.compatible?h("p",{},"Отсутствуют · "+x.missing.join(", ")):null,
          changed?h("p",{class:"attention"},"Автозамена пропущена · "+x.changed.join(", ")):null,
          h("div",{class:"ve-actions"},x.ok&&x.compatible?action():null,
            x.size?quick("Папка","folder",()=>open(x.id)):null,
            x.compatible&&x.switches.length?quick("Графика","sliders",()=>ctx.go("graphics",["upscaler"])):null));
        const expand=h("button",{type:"button",class:"package-chevron","aria-expanded":String(!detail.hidden),
          "aria-controls":detail.id,"aria-label":"Подробности · "+x.title,onclick:()=>{
            detail.hidden=!detail.hidden;
            if(detail.hidden)opened.delete(x.id);else opened.add(x.id);
            expand.setAttribute("aria-expanded",String(!detail.hidden));
          }},ctx.icon("chevron-down"));
        const name=h("button",{type:"button",class:"package-name",onclick:()=>expand.click()},
          ctx.icon("package"),h("span",{class:"ve-copy"},h("strong",{},x.title),
            h("small",{},(x.switches[0]?.blocked||x.usage)+(x.size||x.library_size?" · "+ctx.fmt.bytes(x.size||x.library_size):"")),
            x.id==="sl"&&x.switches[0]?.on?h("small",{class:x.presented===false?"attention":""},
              x.presented===true?"В последнем запуске Streamline показал дополнительный кадр.":
              x.presented===false?"В последнем запуске Streamline не вывел дополнительных кадров.":"Нет подтверждения вывода кадров. Проверьте после игры."):null));
        return h("div",{class:"package-row","data-component":x.id},
          h("div",{class:"package-main"},name,h("span",{class:"ve-flag "+(changed?"warn":x.ok&&x.compatible?"":"note")},state),
            controls,expand),detail);
      }
      const inactive=h("details",{class:"extras package-inactive"},
        h("summary",{},"Другие компоненты · "+optional.length),optional.map(line));
      inactive.open=opened.has("inactive");
      inactive.ontoggle=()=>{if(inactive.isConnected){if(inactive.open)opened.add("inactive");else opened.delete("inactive");}};
      host.replaceChildren(setup,
        supported.some(x=>x.switches.length)?h("section",{class:"ve-panel"},h("div",{class:"ve-head"},h("strong",{},"Графика"),
          h("small",{},"Применится при следующем запуске игры")),supported.filter(x=>x.switches.length).map(line)):h("div"),
        nvidia,more,
        h("section",{class:"ve-panel"},h("div",{class:"ve-head"},h("strong",{},"Библиотеки")),
          supported.filter(x=>!x.switches.length).map(line),optional.length?inactive:null));
      if(backup)host.append(button({label:"Откатить установку",title:backup.keys.map(k=>titles[k]||k).join(", "),icon:"undo",disabled,
        onClick:async()=>{if(await ui.confirm({title:"Вернуть предыдущие файлы?",text:"Текущие версии останутся в резервной копии. Автоустановка может вернуть недостающие библиотеки при следующем старте.",confirmLabel:"Вернуть"})){
          await api.post("/api/components/rollback",{name:backup.name});await load(true);await ctx.refresh();
        }}}));
    }

    // The setup job can also enable the model after rechecking the active adapter.
    const told={frame_warp:h("small",{"aria-live":"polite"}),neural:h("small",{"aria-live":"polite"})};
    const flag=(state,text)=>h("span",{class:"ve-flag "+(state==="ok"?"":state==="warn"?"warn":"note")},text);
    const line=(label,text,...tail)=>h("div",{class:"ve-row"},h("div",{class:"ve-copy"},h("strong",label),h("small",text)),tail);
    const fact=c=>line(c.label,c.text,flag(c.state,{ok:"Подходит",warn:"Проверить"}[c.state]||"Инфо"));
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
      if(again){say("frame_warp","");say("neural","");checked.textContent="Проверено в "+new Date().toLocaleTimeString(LOCALE);}
    }
    async function apply(name,file,action,enabled=false){
      if(working)return;
      const root=data.root;
      if(enabled&&name==="frame_warp"&&data.items.some(x=>x.switches?.some(s=>s.on&&["frames","dlss_fg"].includes(s.key)))&&
        !await ui.confirm({title:"Включить Frame Warp?",text:"City отключит генерацию кадров. Эти режимы нельзя использовать вместе.",confirmLabel:"Включить"})){await load();return;}
      if(action==="repair"&&!await ui.confirm({title:"Восстановить модуль?",text:"Текущий файл сохранится в резервной копии.",items:[file.path],confirmLabel:"Восстановить"}))return;
      if(action==="delete"&&!await ui.confirm({title:"Убрать модуль?",text:"Файл переместится в резервную копию сборки.",items:[file.path],danger:true,confirmLabel:"Убрать"}))return;
      try{
        if(action==="auto"||action==="repair"){
          lock(true);
          say(name,"Проверка файлов и подготовка загрузки…");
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
          say(name,"Файл перенесён в резервную копию.");
        }else if(action!=="toggle"){
          say(name,"Выберите библиотеку в открывшемся окне.");
          const r=await api.post("/api/components/import",{root,id:file.id});
          if(r.cancelled){say(name,"");return;}
          say(name,"Файл установлен и проверен.");
        }
        if(action==="toggle"||enabled){
          await api.post("/api/components/toggle",{root,id:file.id,control:name,enabled});
          say(name,enabled?"Включено для следующего запуска с DLSS.":"Выключено. Библиотека сохранена.");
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
        const hint=!card.declared?"Эта сборка позволяет установить файл. Для включения нужна поддержка в движке.":
          !suitable?"Нет совместимой модели для выбранной видеокарты.":
          missing?(warp?"NVIDIA 310.7 · без генерации кадров":file.id==="nr-compat"?"RTX 30 / 40 · openNR · эксперимент":"RTX 50 · NVIDIA 310.9.16.0")+
            " · "+(file.download_size/1048576).toLocaleString(LOCALE,{maximumFractionDigits:1})+" МБ":
          card.ready?(on?"Выбран для следующего запуска":"Включение выберет масштабирование DLSS."):
          card.checks.find(x=>x.state==="warn")?.text||card.state_text;
        const moreInfo=h("details",{class:"extras model-details"},h("summary",{},"Проверка и файлы"),
          card.files.map(f=>h("div",{class:"ve-row ve-component"},
            h("div",{class:"ve-copy"},h("strong",{},f.title),h("small",{},f.description),
              h("small",{class:"mono selectable"},f.spec),f.why?h("small",{class:"ve-missing"},f.why):null,
              f.lines.map(x=>h("small",{},x)),h("small",{},f.note)),
            h("div",{class:"ve-actions"},
              f.state==="missing"?action(f,"Автоустановка","auto"):f.state==="changed"?action(f,"Восстановить","repair"):null,
              action(f,f.state==="missing"?"Свой файл":"Заменить","manual"),
              ["ok","changed"].includes(f.state)?action(f,"Убрать","delete"):null))),
          card.checks.map(fact),warp?line("Источник",card.credit):ui.table({dense:true,caption:"Совместимость DLSS 5",rows:card.matrix,
            columns:[{key:"label",label:"Видеокарта",render:r=>r.label+(r.current?" · Этот ПК":"")},
              {key:"backend_text",label:"Модуль"},{key:"driver",label:"Драйвер"},{key:"state_text",label:"Проверка"}]}));
        moreInfo.open=opened.has(name);
        moreInfo.ontoggle=()=>{if(moreInfo.isConnected){if(moreInfo.open)opened.add(name);else opened.delete(name);}};
        const sw=ui.toggle({checked:on,ariaLabel:card.title+" · Вкл / Выкл",disabled:disabled||!card.declared||
          (!on&&(!suitable||(!missing&&!card.ready))),onChange:v=>apply(name,file,v&&missing?"auto":"toggle",v)});
        return h("div",{class:"model-card","data-model":name},
          h("div",{class:"package-main"},
            h("div",{class:"ve-copy model-copy"},h("strong",{},card.title),h("small",{},hint),told[name]),
            h("div",{class:"package-actions"},
              missing&&suitable?action(file,"Установить и включить","auto",true):
                missing?flag("note",pc.adapter?"Недоступно":"Проверка ПК") :
                file.state==="changed"?action(file,"Восстановить","repair",suitable):flag(card.ready?"ok":"note",card.ready?"Проверено":file.state==="ok"?"Установлен":"Проверить"),
              h("label",{class:"component-switch"},h("span",{},on?"Вкл":"Выкл"),sw))),moreInfo);
      }
      extra.replaceChildren(...[pc.fixture?line("Оборудование",pc.fixture):null,model("neural"),model("frame_warp")].filter(Boolean));
      checked.textContent=pc.adapter||"";
    }
    await load();
  }
};
