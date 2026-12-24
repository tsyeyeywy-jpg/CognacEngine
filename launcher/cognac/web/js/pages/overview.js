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
    const checks=h("div",{class:"setup-list"}),profile=h("div",{class:"config-grid"});
    const gpu=h("span",{class:"gpu-title"});
    const meters=["CPU","GPU","ОЗУ","VRAM"].map(title=>{
      const value=h("strong",{},"—"),bar=h("i",{class:"dial","aria-hidden":"true"});
      return {node:h("div",{class:"meter"},bar,h("div",{},h("small",{},title),value)),
        set(n,tooltip){
          value.textContent=Number.isFinite(n)?Math.round(n)+" %":"—";
          value.title=tooltip||"";
          bar.style.setProperty("--used",Number.isFinite(n)?Math.min(100,Math.max(0,n))+"%":"0%");
        }};
    });
    function sample(s){
      if(!s)return;
      const ram=(n,t)=>Number.isFinite(n)&&t>0?n/t*100:null;
      meters[0].set(s.cpu_percent);
      meters[1].set(s.gpu_percent,s.gpu_why||"");
      meters[2].set(ram(s.ram_used_mb,s.ram_total_mb));
      meters[3].set(ram(s.vram_used_mb,s.vram_total_mb),s.gpu_why);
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
    const summary=h("div",{class:"ce-summary"});
    const launchBar=h("div",{class:"ce-launch"});
    el.append(h("div",{class:"ce-cover"},hero,launchBar),
      h("div",{class:"ce-dashboard"},
        h("section",{class:"block ce-setup"},head("Перед запуском",link("Диагностика","health")),checks),
        h("section",{class:"block ce-config"},head("Параметры изображения",link("Настроить","graphics")),summary,profile),
        h("section",{class:"block telemetry"},head(h("span",{},"Система",gpu),link("Мониторинг","monitor")),
          h("div",{class:"meters"},meters.map(m=>m.node))),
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
    let pending=0;
    async function load(){
      const serial=++pending;
      const [f,lib]=await Promise.all(["runner/preflight","components/list"].map(id=>api.get(id,null,{signal})));
      if(signal.aborted||serial!==pending)return;
      const s=ctx.state(),rt=s.runtimes?.active,d=f.describe||{},run=s.runner||{};
      const needed=lib.items.filter(x=>x.required),good=needed.filter(x=>x.ok);
      const ok=rt?.status==="supported",game=f.game_exe_present,libs=good.length===needed.length;
      const busy=run.busy||run.running||run.other_game;
      const ready=ok&&game&&libs&&!f.refusal&&!f.describe_error;
      const [label,ic,action]=busy?["Перейти к сеансу","activity",()=>go("home",["session"])]:
        !ok?["Выбрать сборку","package",()=>go("settings")]:
        !game?["Выбрать папку игры","folder-open",pick]:!libs?["Проверить компоненты","package",()=>go("components")]:
        !ready?["Открыть диагностику","shield",()=>go("health")]:
        [s.app.can_run?"Запустить":"Показать команду","play",launch];
      const heading=rt?.adapter==="cognac-package"?"Cognac Engine":rt?.label||"Cognac Engine";
      const consoleLabel={"series-s":"Series S","series-x":"Series X","ps5-pro":"PS5 Pro"}[d.console_profile||d.console];
      const render=d.render?.join(" × "),output=d.output?.join(" × ");
      const modes={"0.42":"Макс. FPS","0.5":"Производительность","0.58":"Баланс","0.667":"Качество","1":d.upscaler==="dlss"?"DLAA":"Нативное"};
      const mode=modes[String(d.render_scale)] || (d.render_scale?Math.round(d.render_scale*100)+"%":"Авто");
      const cells=[["Консоль",consoleLabel,"console"],["Рендер",render,"scale"],["Вывод",output,"output"],
        ["Масштабирование",d.upscaler&&d.upscaler!=="off"?d.upscaler.toUpperCase()+" · "+mode:mode,"upscaler"]];
      summary.hidden=!d.output;
      summary.replaceChildren(...cells.map(([key,val,target])=>h("button",{type:"button",onclick:()=>go("graphics",[target])},
        h("small",{},key),h("strong",{},val||"Авто"))));
      const status=busy?"Активный сеанс":ready?"Всё готово":!ok?"Нужна сборка":!game?"Укажите папку игры":!libs?"Нужны библиотеки":"Проверьте настройки";
      hero.replaceChildren(h("div",{class:"mesh","aria-hidden":"true"}),
        h("div",{class:"hero-text"},
          h("div",{class:"build-line"},"CITY",h("i"),"WINDOWS",rt?.version?h("span",{},"v"+rt.version):null),
          h("h1",{},heading==="Cognac Engine"?["Cognac",h("em",{},"Engine")]:heading)));
      launchBar.replaceChildren(
        h("div",{class:"launch-status "+(busy||ready?"ready":"attention")},icon(busy?"activity":ready?"check-circle":"alert"),status),
        h("div",{class:"hero-actions"},button({label,icon:ic,kind:"primary",size:"l",onClick:action}),
          ui.iconButton({icon:"more",label:"Действия запуска",kind:"secondary",size:"l",onClick:more})));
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
      checks.replaceChildren(line("Сборка",rt?.version||rt?.status_text||"Не выбрана",ok,()=>go("settings")),
        line("Файлы игры",game?"Найдены":"Выбрать папку",game,pick),
        line("Компоненты",needed.length?good.length+" из "+needed.length:"Нет данных",libs&&needed.length,()=>go("components")));
      const values=[d.profile_id==="cognac-console"||d.console_profile==="ps5-pro"?
          ["Режим окна",d.fullscreen?"Без рамки":"В окне","mode"]:["Детализация",d.profile_name?.replace(/^Cognac: /,""),"profile"],
        ["Фильтрация",d.anisotropy,"af"],["Генерация кадров",d.frame_gen?d.frame_gen+"×":"Выкл","fg"],
        ["Лимит кадров",d.fps_cap?d.fps_cap+" FPS":null,"cap"]];
      profile.replaceChildren(...values.map(([name,v,key])=>h("button",{type:"button",onclick:()=>go("graphics",[key])},h("small",{},name),h("strong",{},v||"—"))));
      gpu.textContent=f.facts?.gpus?.[0]?.name||"";
      described=d.runtime==="cognac-package"?d:null;
      await loadFrame();
      sample(f.latest);
    }
    ctx.on("run",()=>ctx.refresh().then(load).catch(ui.report));
    const [,prefs]=await Promise.all([load(),api.get("/api/appearance/editions",null,{signal}).catch(()=>null)]);
    if(!signal.aborted&&prefs)showEdition(prefs);
    if(!signal.aborted&&ctx.route()[0]==="editions"){
      ctx.setRoute([]);
      openEdition().catch(ui.report);
    }
  }
};
