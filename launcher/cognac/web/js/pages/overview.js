import {consolePicker,words as w} from "../presets.js";
import {LOCALE} from "../i18n.js";
import {editEdition,editionLabel} from "../editions.js";

// Entry point for an idle launcher. Keep live counters separate from the readiness report.
export default {
  id:"home",
  async mount(el,ctx){
    el.classList.add("ce-overview");
    const {ui,icon,api,go,signal}=ctx,{h,button}=ui;
    const link=(label,id,rest=[])=>button({label,kind:"ghost",size:"s",iconRight:"chevron-right",onClick:()=>go(id,rest)});
    const head=(title,action)=>h("div",{class:"block-head"},h("h2",{},title),action);
    const hero=h("section",{class:"overview-hero"},ui.skeleton({height:"7rem"}));
    const steamURL="/api/appearance/steam";
    const steam=button({label:"Add to Steam",icon:"steam",class:"steam-add",size:"s",onClick:addSteam});
    function renderSteam({status}){
      steam.dataset.status=status;
      const queued=status==="queued",added=status==="added"||status==="present";
      steam.setLabel(queued?w("Steam queued","В очереди Steam"):added?w("In Steam","Уже в Steam"):"Add to Steam");
      steam.title=queued?w("Exit Steam to finish or click to cancel","Выйдите из Steam для записи или нажмите для отмены"):
        w("Launch Cognac City from Steam with the current profile","Запуск Cognac City через Steam с текущим профилем");
      steam.setAttribute("aria-label",steam.textContent);
    }
    async function addSteam(){
      const info=await api.get(steamURL,null,{signal});
      if(info.status==="queued"){
        const cancel=await ui.modal({title:w("Waiting for Steam","Ожидаем закрытия Steam"),icon:"steam",
          body:h("p",{},w("Exit Steam completely. Keep Cognac open or reopen it before starting Steam again.",
            "Полностью выйдите из Steam. Оставьте Cognac открытым или запустите его снова до следующего запуска Steam.")),
          actions:[{label:w("Keep waiting","Подождать")},{label:w("Cancel request","Отменить добавление"),value:true}]}).open();
        if(cancel)renderSteam(await api.post(steamURL,{action:"cancel"}));
        return;
      }
      let account=info.active;
      if(!account && info.accounts.length>1){
        const title=w("Steam account","Аккаунт Steam");
        const options=info.accounts.map(id=>({value:id,label:"Steam #"+id}));
        account=options[0].value;
        const picker=ui.select({ariaLabel:title,options,block:true,value:account,onChange:id=>{account=id;}});
        const chosen=await ui.modal({title,icon:"steam",
          body:h("div",{class:"stack"},h("p",{},w("Select the library for Cognac City.","В какую библиотеку добавить Cognac City?")),picker),
          actions:[{label:w("Cancel","Отмена")},{label:"Add to Steam",kind:"primary",value:true}]}).open();
        if(!chosen)return;
      }
      const result=await api.post(steamURL,{action:"add",account});
      renderSteam(result);
      const queued=result.status==="queued";
      const msg=queued?w("Exit Steam completely. Keep Cognac open to add the shortcut automatically.",
        "Полностью выйдите из Steam и оставьте Cognac открытым. Ярлык добавится автоматически."):
        result.status==="present"?w("Cognac City is already in Steam.","Cognac City уже в библиотеке Steam."):
        w("Open Steam to play Cognac City.","Cognac City добавлен. Откройте библиотеку Steam.");
      ctx.toast(msg,queued?"info":"ok");
    }
    ctx.on("steam",renderSteam);
    renderSteam({status:"ready"});
    api.get(steamURL,null,{signal}).then(info=>{
      if(!signal.aborted&&steam.dataset.status==="ready")renderSteam(info);
    }).catch(()=>{});
    const scenes=[
      ["coast",w("Sunset boulevard","Бульвар на закате")],
      ["drive",w("Coastal highway","Прибрежная трасса")],
      ["night",w("City at night","Ночной город")]
    ];
    const backdrop=h("span",{class:"hero-landscape","aria-hidden":"true"});
    const gallery=h("div",{class:"hero-gallery",role:"group","aria-label":w("Banner","Баннер")});
    function selectScene(scene){
      backdrop.dataset.scene=scene;
      for(const btn of gallery.children)btn.setAttribute("aria-pressed",String(btn.dataset.scene===scene));
    }
    for(const [scene,title] of scenes){
      gallery.append(h("button",{type:"button",dataset:{scene},title,"aria-label":title,onclick:()=>{
        if(scene===backdrop.dataset.scene)return;
        const old=backdrop.cloneNode();
        if(document.documentElement.dataset.motion==="on"&&!matchMedia("(prefers-reduced-motion: reduce)").matches){
          old.classList.add("old-landscape");
          backdrop.after(old);
          old.addEventListener("animationend",()=>old.remove(),{once:true});
          setTimeout(()=>old.remove(),600);
        }
        selectScene(scene);
        try{localStorage.setItem("cognac.banner",scene);}catch{}
      }}));
    }
    let scene;
    try{scene=localStorage.getItem("cognac.banner");}catch{}
    selectScene(scenes.some(([id])=>id===scene)?scene:"coast");
    const checks=h("div",{class:"setup-list"});
    const gpu=h("span",{class:"gpu-title"});
    let otherAdapter=false;
    const meters=["CPU","GPU","RAM","VRAM"].map(title=>{
      const value=h("strong",{},"—"),bar=h("i",{class:"dial","aria-hidden":"true"});
      return {node:h("div",{class:"meter"},h("div",{},h("small",{},title),value),bar),
        set(n,tooltip){
          value.textContent=Number.isFinite(n)?Math.round(n)+" %":"—";
          value.title=tooltip||"";
          bar.style.setProperty("--used",Number.isFinite(n)?Math.min(100,Math.max(0,n))+"%":"0%");
        }};
    });
    function sample(s){
      if(!s||document.hidden)return;
      const ram=(n,t)=>Number.isFinite(n)&&t>0?n/t*100:null;
      meters[0].set(s.cpu_percent);
      meters[1].set(otherAdapter?null:s.gpu_percent,s.gpu_why||"");
      meters[2].set(ram(s.ram_used_mb,s.ram_total_mb));
      meters[3].set(otherAdapter?null:ram(s.vram_used_mb,s.vram_total_mb),s.gpu_why);
    }
    ctx.on("sample",sample);
    const editions=button({label:"Издания и наборы",icon:"package",class:"edition-open",kind:"ghost",size:"s",onClick:openEdition});
    function showEdition(prefs){
      const label=editionLabel(prefs);
      editions.replaceChildren(icon("package"),h("span",{},label));
      editions.title="Профили установок · "+label;
    }
    async function openEdition(){
      await editEdition(ctx,async prefs=>{showEdition(prefs);await load();});
    }
    // What the frame is made of: the settings for the next start, and what the runtime itself measured.
    const frameWhen=h("span",{class:"gpu-title"}), frameSet=h("div",{class:"frame-grid"}), frameNow=h("div",{class:"frame-grid"});
    const frameBlock=h("section",{class:"block ce-frame",hidden:true},
      head(h("span",{},"Кадр",frameWhen),link("Настроить","graphics",["profile"])),
      h("small",{class:"frame-label"},"Режим"),frameSet,h("small",{class:"frame-label"},"Измерено рантаймом"),frameNow);
    let described=null, measured=null;
    const cell=(name,value,note)=>h("div",{class:"frame-cell",title:note||""},h("small",{},name),h("strong",{},value||"—"));
    const onOff=x=>x===true?"Вкл":x===false?"Выкл":null;
    function drawFrame(){
      const d=described, m=measured;
      frameBlock.hidden=!d||!m?.active;
      if(frameBlock.hidden)return;
      const now=m.live?m.now:null, seen=now||m.scene, real=Boolean(now?.render);
      const side=x=>x?.join(" × "), one=x=>Number.isFinite(x)?x.toLocaleString(LOCALE,{maximumFractionDigits:1}):null;
      const gib=x=>Number.isFinite(x)?one(x/1024)+" ГиБ":null, ms=x=>Number.isFinite(x)?one(x)+" мс":null;
      const render=now?.render||d.render, output=now?.output||d.output;
      const neural={on:"Вкл",off:"Выкл",aside:"Пауза: кадр слишком долгий"}[now?.neural]||onOff(d.neural);
      const source=real?"По журналу игры сейчас":"По настройкам для следующего запуска";
      frameWhen.textContent=m.live?"Сейчас":m.scene?"Последний сеанс"+(m.at?" · "+new Date(m.at*1000).toLocaleString(LOCALE,{dateStyle:"short",timeStyle:"short"}):""):"Замеров ещё нет";
      frameSet.replaceChildren(
        cell("Рендер",side(render),source),cell("Вывод",side(output),source),
        cell("Масштаб",render&&output?Math.round(render[0]/output[0]*100)+" %":null,source),
        cell("Трассировка",onOff(now?.rays??d.rays),"Лучи для теней от солнца и отражений. В игре: F10 → «Трассировка лучей»."),
        cell("DLSS",(now?now.upscaler==="dlss":d.upscaler==="dlss")?"Вкл"+(d.dlss_preset?" · "+d.dlss_preset:""):"Выкл",source),
        cell("Neural Rendering",neural,source));
      const limits={gpu:"Видеокарта",cpu:"Процессор",cap:"Лимит FPS"};
      const peak=!m.live&&seen?.vram_peak_mb;
      frameNow.replaceChildren(
        cell("Реальный FPS",one(seen?.fps),m.live?"За последние 5 секунд, без созданных кадров":"Среднее по игровым сценам сеанса, без созданных кадров"),
        cell("Кадр",ms(seen?.frame_ms),m.live?"Среднее за последние 5 секунд":"Медиана по игровым сценам сеанса"),
        cell("GPU",ms(seen?.gpu_ms),"Работа видеокарты на кадр"),
        cell("CPU",ms(seen?.cpu_ms),Number.isFinite(seen?.cpu_ms)?"Самый занятый поток на кадр, а не сумма всех потоков":"Этот рантайм не пишет время процессора"),
        cell("VRAM, измерено",gib(peak||seen?.vram_mb),(peak?"Наибольшее за сеанс. ":"")+"Счётчик Windows для процесса игры"+(seen?.vram_budget_mb?". Бюджет "+gib(seen.vram_budget_mb):"")),
        cell("VRAM, ориентир",m.estimate_gb?one(m.estimate_gb)+" ГиБ":null,"Расчётная оценка по разрешению вывода, не замер"),
        cell("Сдерживает",limits[seen?.limit]||(seen?"Недостаточно данных":null),"Называется, только когда сходятся два показателя"));
    }
    async function loadFrame(){
      const got=await api.get("/api/runtimes/frame",null,{signal}).catch(()=>null);
      if(signal.aborted)return;
      measured=got;
      drawFrame();
    }
    // The runtime reports each five seconds; nothing is asked while the page is not looked at or no game runs.
    const poll=setInterval(()=>{
      if(!document.hidden&&(measured?.live||ctx.state().runner?.running))loadFrame();
    },5000);
    signal.addEventListener("abort",()=>clearInterval(poll));
    const panel=h("div",{class:"launch-panel"}),profiles=h("div"),details=h("div",{class:"gpu-info"});
    const launchBar=h("div",{class:"launch-controls"}), extras=h("div",{class:"launch-extras"});
    panel.append(launchBar,extras);
    const heading=(ic,text)=>h("span",{},icon(ic),text);
    el.append(hero,panel,profiles,
      h("div",{class:"ce-dashboard"},
        h("section",{class:"block ce-setup"},head(heading("shield-check","Перед запуском"),link("Диагностика","health")),checks),
        h("section",{class:"block telemetry"},head(heading("activity",w("My PC","Мой ПК")),link("Мониторинг","monitor")),
          details,h("div",{class:"meters"},meters.map(m=>m.node))),
        frameBlock),
      h("div",{class:"quick-row"},editions,
        [["history","История запусков","home",["session"]],["target","Подбор настроек","tuning"],["layers","Шейдеры","shaders"],["folder","Папки","settings"]]
        .map(([ic,label,id,rest])=>button({label,icon:ic,kind:"ghost",size:"s",onClick:()=>go(id,rest)}))));
    async function pick(){
      if(ctx.state().app.isolated||!ctx.state().app.can_run)return go("settings");
      const ans=await api.post("/api/appearance/pick-folder",{what:"game_dir"});
      if(ans.chosen){await ctx.refresh();await load();}
    }
    async function launch(){
      const r=await api.post("/api/runner/play",{});
      if(!r.preview)return go("home",["session"]);
      await ui.modal({title:"Команда запуска",body:h("p",{class:"selectable"},r.would_run.join(" ")),actions:[{label:"Закрыть",value:true}]}).open();
    }
    let pending=0, saving=false, updating=false;
    const get=part=>api.get("/api/"+part,null,{signal});
    async function change(part,patch){
      if(saving||signal.aborted)return;
      saving=true;panel.inert=profiles.inert=true;
      try{
        const result=await api.post("/api/"+part,patch);
        if(result.preview)ctx.toast(w("Read-only preview","Только просмотр"),"info");
        await ctx.refresh();
        await load();
      }finally{saving=false;panel.inert=profiles.inert=false;}
    }
    function showPC(pc){
      const a=pc?.adapter;
      otherAdapter=a?.vendor!=="nvidia"||pc?.adapters?.filter(g=>g.vendor==="nvidia").length>1;
      gpu.textContent=a?.name||w("GPU not detected","Карта не определена");
      const mem=x=>Number.isFinite(x)?x.toLocaleString(LOCALE,{maximumFractionDigits:1})+" "+w("GiB","ГиБ"):"";
      const info=[mem(a?.vram_gb),a?.driver&&w("Driver ","Драйвер ")+a.driver,pc?.fixture?w("Test data","Тестовые данные"):null];
      details.replaceChildren(h("button",{type:"button",onclick:()=>go("system")},
        icon("gpu"),h("span",{},gpu,h("small",{},info.filter(Boolean).join(" · "))),icon("chevron-right")),
        h("small",{},[pc?.cpu?.name,pc?.ram?.free_gb!=null?w("Free ","Свободно ")+mem(pc.ram.free_gb)+" RAM":null].filter(Boolean).join(" · ")));
    }
    async function load(){
      const serial=++pending;
      const [f,lib,list,settings,pc,updates]=await Promise.all([get("runner/preflight"),get("components/list"),
        get("runtimes/list"),get("runtimes/cognac"),get("hardware/pc").catch(()=>null),get("updates/status").catch(()=>null)]);
      if(signal.aborted||serial!==pending)return;
      showPC(pc);
      const s=ctx.state(),rt=s.runtimes?.active,d=f.describe||{},run=s.runner||{};
      const needed=lib.items.filter(x=>x.required),good=needed.filter(x=>x.ok);
      const ok=rt?.status==="supported",game=f.game_exe_present,libs=good.length===needed.length;
      const busy=run.busy||run.running||run.other_game;
      const ready=ok&&game&&libs&&!f.refusal&&!f.describe_error;
      updating=!!updates?.busy;
      const [label,ic,action]=busy?[w("Session","К сеансу"),"activity",()=>go("home",["session"])]:
        updating?[w("Updating","Обновление"),"download",()=>go("transfers")]:
        !ok?[w("Versions","Версии"),"layers",()=>go("releases")]:
        !game?[w("Game folder","Папка игры"),"folder-open",pick]:
        !libs?[w("Components","Компоненты"),"package",()=>go("components")]:
        !ready?[w("Diagnostics","Диагностика"),"shield",()=>go("health")]:
        [s.app.can_run?w("Play","Играть"):w("Command","Команда"),"play",launch];
      const status=busy?"Активный сеанс":updating?w("Updating","Обновление"):ready?"Всё готово":!ok?"Нужна сборка":!game?"Укажите папку игры":!libs?"Нужны библиотеки":"Проверьте настройки";
      const version=rt?.version||updates?.runtime?.latest;
      hero.replaceChildren(backdrop,gallery,steam,h("div",{class:"hero-text"},
        h("div",{class:"hero-kicker"},icon("engine"),"Cognac Engine"),
        h("h1",{},h("span",{},"COGNAC")," ",h("em",{},"CITY")),
        h("div",{class:"build-line"},icon("windows"),"Windows x64",h("i"),icon("shader"),"DirectX 12",version?[h("i"),icon("layers"),"v"+version]:null),
        h("div",{class:"launch-status "+(busy||ready&&!updating?"ready":"attention")},h("i"),status)),
        ui.iconButton({icon:"more",label:"Действия запуска",kind:"secondary",size:"s",onClick:more}));
      const save=patch=>change("runtimes/cognac",patch);
      const v=settings.values||{},choices=settings.choices||{};
      const field=(title,ic,control)=>h("div",{class:"launch-field"},h("small",{},icon(ic),title),control);
      const versions=list.runtimes.map(r=>({value:r.id,label:r.version?(r.experimental?"Next ":"v")+r.version:r.label,
        disabled:r.status==="unsupported",hint:r.label}));
      const manage=w("Manage versions","Управление версиями");
      const builds=ui.select({ariaLabel:w("Version","Версия"),value:list.runtimes.find(r=>r.active)?.id,block:true,
        placeholder:w("Select a build","Выбрать сборку"),options:[...versions,{value:"manage",label:manage}],
        onChange:id=>id==="manage"?go("releases"):change("runtimes/activate",{id})});
      const name=x=>x==="off"?w("Off","Выкл"):x.replace(/(\d)x(\d)/,"$1 × $2").toUpperCase();
      const preview=!s.app.can_run||s.app.isolated;
      const option=(key,title,value,format=name)=>{
        const opts=choices[key]?.filter(x=>key!=="output"||x!=="1600x900"||v.output===x);
        return opts?.length&&!preview?ui.select({ariaLabel:title,value:v[key],block:true,
          options:opts.map(x=>({value:x,label:format(x)})),onChange:x=>save({[key]:x})}):
          button({label:value||w("Configure","Настроить"),class:"launch-link",iconRight:"chevron-right",onClick:()=>go("graphics",[key])});
      };
      const resolution=w("Resolution","Разрешение"),scaler=w("Upscaling","Масштабирование");
      const output=d.output?.join(" × ");
      launchBar.replaceChildren(field(w("Version","Версия"),"layers",builds),
        field(resolution,"monitor",option("output",resolution,output)),
        field(scaler,"maximize",option("upscaler",scaler,d.upscaler&&d.upscaler!=="stretch"?name(d.upscaler):w("Game default","В игре"),x=>x==="off"?w("Off","Выкл"):x.toUpperCase())),
        button({label,icon:ic,class:"play-action",kind:"primary",size:"l",onClick:action}));
      const fact=(name,value,key)=>h("button",{type:"button",onclick:()=>go("graphics",[key])},icon(({scale:"monitor",profile:"shader",cap:"activity",fg:"layers"})[key]||"sliders"),h("span",{},name),h("strong",{},value||"—"));
      const render=d.render?.join(" × ");
      const fg=w("Frame generation","Генерация кадров"),fgInfo=settings.optional?.find(r=>r.key==="fg");
      extras.replaceChildren(fact(w("Render","Рендер"),render,"scale"),
        fgInfo?.available&&choices.fg?.length&&!preview?h("div",{class:"quick-fg"},icon("layers"),fg,option("fg",fg,null,x=>x==="off"?w("Off","Выкл"):x.replace("x","×"))):
          fact(fg,d.frame_gen?d.frame_gen+"×":w("Off","Выкл"),"fg"),
        fact("Ray Tracing",onOff(d.rays??d.ray_tracing),"profile"),fact(w("FPS limit","Лимит FPS"),d.fps_cap,"cap"),
        button({label:w("Graphics","Графика"),class:"to-graphics",icon:"sliders",kind:"ghost",size:"s",onClick:()=>go("graphics")}));
      const previous=profiles.querySelector(".console-card[aria-pressed=true]")?.dataset.model;
      const picker=consolePicker(ctx,settings,save,pc);
      if(picker && previous && previous!==v.console){
        picker.querySelector(".console-card[aria-pressed=true]")?.classList.add("just-selected");
      }
      profiles.replaceChildren(...(picker?[picker]:[]));
      async function more(){
        const answer=await ui.modal({title:"Действия запуска",body:h("div",{class:"action-stack"},
          [["Сеанс и журнал","home","list"],["Настроить запуск","settings","settings"],["Безопасный запуск","safe","shield"]].map(([label,id,ic])=>
            button({label,icon:ic,disabled:id==="safe"&&(!ready||Boolean(busy)||!lib.root),onClick:e=>{
              e.currentTarget.closest("dialog").close();if(id==="safe")return import("../cognac.js").then(m=>m.safeStart(api,ui));
              go(id,id==="home"?["session"]:[]);
            }}))),actions:[{label:"Закрыть",value:true}]}).open();
      }
      function line(title,value,pass,click){
        return h("button",{type:"button",class:"setup-row",onclick:()=>Promise.resolve(click()).catch(ui.report)},
          h("span",{class:pass?"pass":"attention"},icon(pass?"check-circle":"alert")),
          h("span",{},title),h("small",{title:value},value),icon("chevron-right"));
      }
      const shader=s.shaders;
      const dx=pc?.checks?.find(x=>x.id==="d3d12");
      checks.replaceChildren(
        line("Файлы игры",game?"Найдены":"Выбрать папку",game,pick),
        line("Компоненты",needed.length?good.length+" / "+needed.length:w("No data","Нет данных"),libs&&needed.length,()=>go("components")),
        line("Direct3D 12",pc?.adapter?.d3d12?.feature_level?.replace("_",".")||w("Check","Проверить"),dx?.state==="yes",()=>go("system")),
        line(w("Shader cache","Кэш шейдеров"),shader?.stale?.length?w("Outdated","Устарел"):shader?.available?w("Report available","Есть отчёт"):w("No report","Нет отчёта"),
          shader?.available&&!shader?.stale?.length,()=>go("shaders")));
      described=d.runtime==="cognac-package"?d:null;
      await loadFrame();
      sample(f.latest);
    }
    ctx.on("changed",event=>{
      if(event?.module==="hardware"&&!saving)load().catch(ui.report);
    });
    ctx.on("updates",s=>{if(updating!==!!s.busy)ctx.refresh().then(load).catch(ui.report);});
    ctx.on("job",j=>{
      if(["updates","component-setup"].includes(j.name)&&j.state!=="running")ctx.refresh().then(load).catch(ui.report);
    });
    ctx.on("run",()=>ctx.refresh().then(load).catch(ui.report));
    const [,prefs]=await Promise.all([load(),api.get("/api/appearance/editions",null,{signal}).catch(()=>null)]);
    if(!signal.aborted&&prefs)showEdition(prefs);
    if(!signal.aborted&&ctx.route()[0]==="editions"){
      ctx.setRoute([]);
      openEdition().catch(ui.report);
    }
  }
};
