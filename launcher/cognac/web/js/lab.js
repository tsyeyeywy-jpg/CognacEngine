import {LOCALE} from "./i18n.js";
export async function lab(el,ctx){
  const {ui,signal,api}=ctx,{h,button}=ui;
  const rows=h("div"),meta=h("input",{class:"lab-label",maxLength:56,placeholder:"Метка профиля","aria-label":"Метка профиля"});
  const note=h("small",{},"CSV для Cognac.exe · учитывается самый длинный поток одного процесса и цепочки вывода.");
  function draw({items}){
    if(signal.aborted)return;
    rows.replaceChildren();
    if(!items.length)return;
    rows.append(button({label:"Экспорт JSON",icon:"download",disabled:ctx.state().app.isolated||!ctx.state().app.can_run,
      onClick:async()=>{await api.post("/api/hardware/presentmon/export",{});}}));
    const delta=items[1]&&items[0].metric===items[1].metric?items[0].fps-items[1].fps:null;
    if(delta!==null)rows.append(h("p",{class:"muted"},"Последние два замера · "+(delta>0?"+":"")+delta.toFixed(1)+" FPS. Сравнивайте записи одной сцены."));
    for(const r of items){
      const summary=[r.fps+" FPS",r.ms+" мс","1% Low "+(r.low1??"—"),"0,1% Low "+(r.low01??"—")].join("   ·   ");
      rows.append(h("div",{class:"ve-row"},h("div",{class:"ve-copy"},
        h("strong",{},r.label+"   ·   "+summary),h("small",{},new Date(r.time*1000).toLocaleString(LOCALE)+" · "+r.metric+" · "+r.count+" кадров · дольше "+r.threshold+" мс — "+r.hitches),
        r.hitches?h("small",{},"Есть длинные кадры. Сравните повторный проход после прогрева шейдеров."):null)));
    }
  }
  const box=h("details",{class:"ve-panel extras"},h("summary",{},"PresentMon  ·  Импорт и сравнение тестов"),
    h("div",{class:"ve-head"},h("div",{class:"ve-copy"},note),meta,button({label:"Выбрать CSV",icon:"upload",
      disabled:ctx.state().app.isolated||!ctx.state().app.can_run,onClick:async()=>draw(await api.post("/api/hardware/presentmon",{label:meta.value}))})),rows);
  box.ontoggle=()=>{if(box.open)api.get("/api/hardware/presentmon",null,{signal}).then(draw).catch(ui.report);};
  el.append(box);
}
