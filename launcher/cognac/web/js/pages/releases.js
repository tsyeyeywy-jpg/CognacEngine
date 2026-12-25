import {updateCentre,followJob} from "../updates.js";
import {runtimeSection} from "./runtimes-section.js";
import {words as w} from "../presets.js";
import {lang} from "../i18n.js";

export default {
  id:"releases",
  mount(el,ctx){
    const {ui,api,signal,fmt}=ctx,{h,button}=ui;
    const jobs=h("div"),archive=h("div",{class:"version-list"});
    const installed=runtimeSection(ctx);
    const history=h("details",{class:"version-history"},
      h("summary",{},ui.icon("history"),w("Release history","История версий"),ui.icon("chevron-down")),archive,jobs);
    el.append(ui.pageHeader({title:w("Versions","Версии"),
      subtitle:w("Cognac Desktop and City • Signed GitHub releases","Cognac Desktop и City • Подписанные выпуски GitHub"),
      actions:button({icon:"download",label:w("Downloads","Загрузки"),onClick:()=>ctx.go("transfers")})}));
    const dispose=updateCentre(el,ctx,draw);
    el.append(history,installed);
    let fingerprint="";
    function draw(s){
      const rows=s.history||[];
      const id=JSON.stringify(rows);
      if(id===fingerprint)return;
      fingerprint=id;
      archive.replaceChildren(h("p",{class:"muted"},rows.length?
        w("Each selected version installs separately. It stays pinned until you update it manually.",
          "Каждая версия устанавливается отдельно. Обновить её можно вручную."):
        w("Check for updates to load signed releases.","Проверьте обновления, чтобы загрузить список выпусков.")));
      for(const release of rows){
        const details=button({label:w("View","Подробнее"),iconRight:"chevron-right",size:"s",onClick:async()=>{
          const r=await api.post("/api/updates/version",{tag:release.tag});
          if(signal.aborted)return;
          const changes=r.changes?.[lang]||r.changes?.en||[];
          const more=h("div",{class:"archive-details"},
            h("strong",{},r.version?"City "+r.version+" · "+fmt.bytes(r.size):w("Launcher only","Только лаунчер")),
            h("ul",{class:"ve-changes"},changes.map(line=>h("li",{},line))),
            r.version&&!r.compatible?h("p",{},w("A newer launcher is required.","Требуется новая версия лаунчера.")):null);
          const yes=await ui.modal({title:"Cognac "+r.tag+" · "+r.channel,body:more,actions:[
            {label:w("Close","Закрыть")},...(r.compatible?[{label:w("Install separately","Установить отдельно"),value:true,kind:"primary"}]:[])
          ]}).open();
          if(!yes||signal.aborted)return;
          const {job}=await api.post("/api/updates/apply",{what:"install-version",tag:r.tag,sha256:r.sha256});
          await followJob(api,ui,jobs,job);
        }});
        archive.append(h("div",{class:"version-item"},ui.icon("package"),h("strong",{},"Cognac "+release.tag),
          h("small",{},release.prerelease?w("Pre-release","Тестовая"):"Stable"),h("time",{},release.published),details));
      }
    }
    return dispose;
  }
};
