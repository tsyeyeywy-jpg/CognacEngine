import {editEdition,editionLabel} from "../editions.js";

// Entry point for an idle launcher. Keep live counters separate from the readiness report.
export default {
  id:"home",
  async mount(el,ctx){
    const {ui,icon,api,go,signal}=ctx,{h,button}=ui;
    const link=(label,id,rest=[])=>button({label,kind:"ghost",size:"s",iconRight:"chevron-right",onClick:()=>go(id,rest)});
    const head=(title,action)=>h("div",{class:"block-head"},h("h2",{},title),action);
    const hero=h("section",{class:"overview-hero"},ui.skeleton({height:"7rem"}));
    const checks=h("div",{class:"setup-list"}),profile=h("div",{class:"config-grid"});
    const gpu=h("span",{class:"gpu-title"});
    const meters=["CPU","GPU","ОЗУ","VRAM"].map(title=>{
      const value=h("strong",{},"—"),bar=h("i");
      return {node:h("div",{class:"meter"},h("div",{},title,value),h("div",{class:"track"},bar)),
        set(n,tooltip){
          value.textContent=Number.isFinite(n)?Math.round(n)+" %":"—";
          value.title=tooltip||"";
          bar.style.width=Number.isFinite(n)?Math.min(100,Math.max(0,n))+"%":"0%";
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
    el.append(hero,
      h("div",{class:"overview-columns"},
        h("section",{class:"block"},head("Готовность",link("Диагностика","health")),checks),
        h("section",{class:"block"},head("Профиль графики",link("Изменить","graphics")),profile)),
      h("section",{class:"block telemetry"},head(h("span",{},"Система",gpu),link("Мониторинг","monitor")),
        h("div",{class:"meters"},meters.map(m=>m.node))),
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
      const heading=rt?.adapter==="cognac-package"?"Cognac "+(rt.build||"Engine"):rt?.label||"Cognac Engine";
      const status=busy?"Активный сеанс":ready?"Всё готово":!ok?"Нужна сборка":!game?"Укажите папку игры":!libs?"Нужны библиотеки":"Проверьте настройки";
      hero.replaceChildren(h("div",{class:"mesh","aria-hidden":"true"}),
        h("div",{class:"hero-text"},
          h("div",{class:"build-line"},icon("layers"),"Сборка",rt?.version?h("span",{},"v"+rt.version):null),
          h("h1",{},heading),
          h("div",{class:"launch-status "+(busy||ready?"ready":"attention")},icon(ready?"check-circle":busy?"activity":"alert"),status)),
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
      const values=[["Профиль",d.profile_name?.replace(/^Cognac: /,""),"profile"],["Разрешение",d.output?.join(" × "),"output"],
        ["Масштабирование",d.upscaler_text||d.upscaler,"upscaler"],["Лимит кадров",d.fps_cap?d.fps_cap+" FPS":null,"cap"]];
      profile.replaceChildren(...values.map(([name,v,key])=>h("button",{type:"button",onclick:()=>go("graphics",[key])},h("small",{},name),h("strong",{},v||"—"))));
      gpu.textContent=f.facts?.gpus?.[0]?.name||"";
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
