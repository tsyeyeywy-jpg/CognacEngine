import { updateCentre } from "../updates.js";
export default {
  id:"releases",
  mount(el,ctx){
    el.append(ctx.ui.pageHeader({title:"Обновления",subtitle:"GitHub Releases · подпись Ed25519"}));
    const dispose=updateCentre(el,ctx);
    el.append(ctx.ui.button({label:"Открыть очередь загрузок",icon:"download",onClick:()=>ctx.go("transfers")}));
    return dispose;
  }
};
