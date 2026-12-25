export default {
  id:"transfers",
  async mount(el,ctx) {
    const {ui,api,fmt,signal}=ctx,{h,button}=ui;
    const host=h("div",{class:"ve-panel"});
    let pending=false;
    const text={queued:"В очереди",loading:"Загружается",paused:"Пауза",cancelled:"Отменено",error:"Ошибка",done:"Проверено"};
    async function change(action,id,rate){
      draw(await api.post("/api/transfers/queue",{action,id,rate}));
    }
    const rows=new Map();
    function draw(data){
      if(signal.aborted)return;
      if(!data.items.length){
        rows.clear();
        host.replaceChildren(h("div",{class:"ve-head"},h("div",{class:"ve-copy"},h("strong",{},"Очередь пуста"),
          h("small",{},"Здесь появятся пакеты компонентов и обновлений после начала загрузки.")),
          button({label:"Версии",icon:"layers",onClick:()=>ctx.go("releases")}),
          button({label:"Компоненты",icon:"package",onClick:()=>ctx.go("components")})));
        return;
      }
      const keep=new Set();
      data.items.forEach((r,i)=>{
        keep.add(r.id);
        const state=r.state+"-"+r.priority;
        let entry=rows.get(r.id);
        if(!entry||entry.state!==state){
          entry?.node.remove();
          const note=h("small"),actions=h("div",{class:"ve-actions"});
          const add=(action,label,ic)=>actions.append(button({label,icon:ic,size:"s",onClick:()=>change(action,r.id)}));
          if(["loading","queued","paused"].includes(r.state)){
            if(r.state!=="paused")add("pause","Пауза","pause");else add("resume","Продолжить","play");
            if(r.state==="queued")add("priority",r.priority?"Обычный":"Поднять","arrow-up");
            add("cancel","Отменить","x");
          } else if(["error","cancelled"].includes(r.state))add("resume","Повторить","refresh");
          const track=h("progress",{max:1,hidden:r.state!=="loading","aria-label":r.title});
          const node=h("div",{class:"ve-row"},h("div",{class:"ve-copy"},h("strong",{},r.title),note,track),actions);
          if(!rows.size)host.replaceChildren();
          entry={node,note,track,state};rows.set(r.id,entry);
        }
        if(host.children[i]!==entry.node)host.insertBefore(entry.node,host.children[i]||null);
        entry.note.textContent=[text[r.state],r.error,r.done?fmt.bytes(r.done)+(r.total?" / "+fmt.bytes(r.total):""):"",
          r.speed?fmt.bytes(r.speed)+"/с":"",r.eta!=null?"осталось "+r.eta+" с":""].filter(Boolean).join(" · ");
        if(r.total)entry.track.value=r.done/r.total;
      });
      for(const [id,e] of rows)if(!keep.has(id)){e.node.remove();rows.delete(id);}
    }
    const init=await api.get("/api/transfers/queue",null,{signal});
    el.append(ui.pageHeader({title:"Загрузки",subtitle:"До трёх файлов одновременно. После перезапуска загрузки продолжаются в кэш. Для установки повторно выберите пакет."}),
      h("div",{class:"ve-head"},h("strong",{},"Ограничение скорости"),
        ui.select({ariaLabel:"Ограничение скорости",value:String(init.rate),disabled:init.disabled,
          options:[0,512,1024,2048,5120,10240,20480,51200].map(v=>({value:String(v),label:v?v+" КиБ/с":"Без ограничений"})),
          onChange:v=>change("rate",null,Number(v))})),host);
    draw(init);
    ctx.every(1000,async()=>{
      if(pending||document.hidden)return;
      pending=true;
      try{draw(await api.get("/api/transfers/queue",null,{signal}));}catch(e){if(!e.aborted)console.warn(e.message);}finally{pending=false;}
    });
  }
};
