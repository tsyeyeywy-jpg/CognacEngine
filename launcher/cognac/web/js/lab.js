export async function lab(el,ctx){
  const {ui,signal,api}=ctx,{h,button}=ui;
  const rows=h("div"),meta=h("input",{class:"lab-label",maxLength:56,placeholder:"Profile marking","aria-label":"Profile marking"});
  const note=h("small",{},"CSV for Cognac.exe · The longest flow of a single process and output chain is taken into account.");
  function draw({items}){
    if(signal.aborted)return;
    rows.replaceChildren();
    if(!items.length)return;
    rows.append(button({label:"Export JSON",icon:"download",disabled:ctx.state().app.isolated||!ctx.state().app.can_run,
      onClick:async()=>{await api.post("/api/hardware/presentmon/export",{});}}));
    const delta=items[1]&&items[0].metric===items[1].metric?items[0].fps-items[1].fps:null;
    if(delta!==null)rows.append(h("p",{class:"muted"},"Last two measurements · "+(delta>0?"+":"")+delta.toFixed(1)+" FPS. Compare the recordings of one scene."));
    for(const r of items){
      const summary=[r.fps+" FPS",r.ms+" ms","1% Low "+(r.low1??"—"),"0,1% Low "+(r.low01??"—")].join("   ·   ");
      rows.append(h("div",{class:"ve-row"},h("div",{class:"ve-copy"},
        h("strong",{},r.label+"   ·   "+summary),h("small",{},new Date(r.time*1000).toLocaleString(document.documentElement.lang || "en")+" · "+r.metric+" · "+r.count+" staff · longer "+r.threshold+" ms — "+r.hitches),
        r.hitches?h("small",{},"There are long shots. Compare the re-pass after the shaders warm up."):null)));
    }
  }
  const box=h("details",{class:"ve-panel extras"},h("summary",{},"PresentMon  ·  Import and comparison of tests"),
    h("div",{class:"ve-head"},h("div",{class:"ve-copy"},note),meta,button({label:"Choose CSV",icon:"upload",
      disabled:ctx.state().app.isolated||!ctx.state().app.can_run,onClick:async()=>draw(await api.post("/api/hardware/presentmon",{label:meta.value}))})),rows);
  box.ontoggle=()=>{if(box.open)api.get("/api/hardware/presentmon",null,{signal}).then(draw).catch(ui.report);};
  el.append(box);
}
