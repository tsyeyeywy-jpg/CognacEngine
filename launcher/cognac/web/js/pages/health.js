import {LOCALE} from "../i18n.js";
import {safeStart} from "../cognac.js";
export default {
  id:"health",
  async mount(el,ctx){
    const {ui,api,signal}=ctx,{h,button}=ui;
    const items=h("div"),status=h("span",{role:"status"}),active=ctx.state().app.can_run&&!ctx.state().app.isolated;
    async function report(){
      const job=await ctx.trackJob((await api.post("/api/maintenance/report",{})).job);
      if(job.state!=="done")throw new Error(job.error||"Отчёт не создан");
      if(!signal.aborted){
        const result=await api.post("/api/maintenance/report/save",{});
        if(result.saved)ctx.toast("Отчёт сохранён · "+result.saved,"ok");
      }
    }
    el.append(ui.pageHeader({title:"Диагностика",actions:[
      button({label:"Проверить",icon:"refresh",onClick:()=>load(true)}),
      button({label:"Сохранить отчёт",icon:"download",disabled:!active,onClick:report})]}),status,items);
    function row(label,text,state,id){
      return h("div",{class:"ve-row"},ctx.icon(state==="warn"?"alert":state==="ok"?"check-circle":"info",
        {class:state==="warn"?"attention":state==="ok"?"pass":"muted"}),
        h("div",{class:"ve-copy"},h("strong",{},label),h("small",{class:"selectable"},text)),
        id?button({label:({settings:"Настройки",logs:"Журнал",components:"Компоненты",graphics:"Графика",shaders:"Шейдеры"})[id],size:"s",onClick:()=>ctx.go(id)}):null);
    }
    async function load(fresh){
      status.textContent="Идёт проверка…";
      const [pc,lib,runs,logs,f]=await Promise.all(["runtimes/pc","components/list","runner/history","runner/log","runner/preflight"]
        .map(id=>api.get(id,{refresh:fresh?1:0,fresh:fresh?1:0,limit:id==="runner/log"?400:4},{signal})));
      const section=(label,rows)=>h("section",{class:"ve-panel"},h("div",{class:"ve-head"},h("strong",{},label)),rows);
      const found=lib.items.filter(x=>x.required&&!x.ok);
      status.textContent=f.refusal||f.describe_error||(found.length?"Требуется восстановление библиотек":"Проверка запуска завершена");
      const checks=(pc.checks||[]).map(c=>row(c.label,c.text,c.state,c.state!=="warn"?null:
        /папк|игр/i.test(c.label)?"settings":/кэш|шейдер/i.test(c.label)?"shaders":/настро/i.test(c.label)?"graphics":null));
      const deps=lib.items.filter(x=>x.required||x.size).map(x=>row(x.title,x.ok?"SHA-256 совпадает"+(x.signers.length?" · "+x.signers.join(", "):""):
        "Проверить файлы · "+[...x.changed,...x.missing].join(", "),x.ok?"ok":"warn",x.ok?null:"components"));
      const text=(logs.lines||[]).map(x=>x.text||x.line||x).join("\n");
      const advice=[];
      if(/DXGI_ERROR_DEVICE_(HUNG|REMOVED|RESET)|0x887A000[567]/i.test(text))advice.push(row("Устройство DirectX потеряно","Проверьте драйвер GPU и верните штатные частоты. Повторите запуск в безопасном режиме.","warn","logs"));
      if(/0xc0000135|cannot find .*dll|module could not be found/i.test(text))advice.push(row("Библиотека не найдена","Проверьте комплектность библиотек и Visual C++ x64.","warn","components"));
      if(/E_OUTOFMEMORY|0x8007000e/i.test(text))advice.push(row("Недостаточно памяти","Закройте лишние программы и уменьшите масштаб рендера.","warn","graphics"));
      if(!pc.active)checks.push(row("Сборка Cognac","Выберите папку установленной сборки.","note","settings"));
      if(!f.game_exe_present&&!checks.some(x=>x.textContent.includes("Файлы игры")))checks.unshift(row("Файлы игры","Укажите папку игры в настройках.","warn","settings"));
      const history=runs.runs.map(r=>row(new Date(r.when*1000).toLocaleString(LOCALE),[r.profile_name,r.verdict_text||r.verdict].filter(Boolean).join(" · "),r.good?"ok":"warn","logs"));
      items.replaceChildren(section("Система и запуск",checks),section("Целостность компонентов",deps.length?deps:[row("Нет данных","Проверьте выбранную сборку.","note","settings")]),
        section("Сеансы и ошибки",advice.concat(history.length?history:[row("История пуста","После первого запуска здесь появится результат.","note","logs")])),
        h("div",{class:"ve-actions"},button({label:"Безопасный запуск",icon:"shield",disabled:!active||!pc.active||!!f.refusal,onClick:()=>safeStart(api,ui)}),
          button({label:"Восстановить профиль",icon:"history",disabled:!pc.active,onClick:()=>ctx.go("graphics",["history"])})));
    }
    await load(false);
  }
};
