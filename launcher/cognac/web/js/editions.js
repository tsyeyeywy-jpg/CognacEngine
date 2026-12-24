import {t as localText} from "./i18n.js";
// The selected labels point at a local installation. Do not infer ownership from a folder name.
const route="/api/appearance/editions";

export async function editEdition(ctx,changed){
  const {ui,api,signal}=ctx,{h,button}=ui;
  let saved=await api.get(route,null,{signal});
  if(signal.aborted)return;
  let ultimate=saved.ultimateEdition,vice=saved.viceCityPack;
  const body=h("div",{class:"edition-editor"}),fields=h("div",{class:"edition-fields"});
  const pathText=h("div",{class:"edition-path selectable"}),actions=h("div",{class:"ve-actions"});
  const note=h("p",{class:"muted"},localText("Profiles change the folder of the game, rights to add-ons are checked separately."));
  const blocked=!ctx.state().app.can_run||ctx.state().app.isolated;
  const key=()=>(ultimate?"ultimate":"standard")+(vice?"-vice":"");
  const control=ui.segmented({block:true,ariaLabel:localText("Publication"),options:[
    {value:"standard",label:localText("Standard")},{value:"ultimate",label:"Ultimate Edition"}],
    value:ultimate?"ultimate":"standard",onChange:v=>{ultimate=v==="ultimate";paint();}});
  const pack=ui.toggle({checked:vice,ariaLabel:"Vice City Pack",onChange:v=>{vice=v;paint();}});
  const mode=h("div",{class:"edition-mode"},h("div",{class:"ve-copy"},h("strong",{},"Vice City Pack"),
    h("small",{},localText("Separate profile for recruitment «Vice City»"))),pack);
  function paint(){
    const dir=saved.folders[key()];
    pathText.replaceChildren(h("strong",{},dir?localText("Profile folder"):localText("Folder’s not tied")),
      h("span",{},dir||localText("Until binding, the launch folder will remain the same.")));
    actions.replaceChildren(...[
      button({label:localText("Choose folder"),icon:"folder",size:"s",disabled:blocked,onClick:()=>save("pick")}),
      saved.current&&dir!==saved.current?button({label:localText("Use the current"),size:"s",disabled:blocked,onClick:()=>save("current")}):null,
      dir?button({label:localText("Untie"),kind:"ghost",size:"s",disabled:blocked,onClick:()=>save("unbind")}):null].filter(Boolean));
  }
  fields.append(control,mode,pathText,actions);
  const profiles=h("details",{class:"extras"},h("summary",{},localText("Game folder profiles")),fields,note);
  const store=h("section",{class:"edition-store"});
  function renderStore(){
    const state=saved.store;
    profiles.open=!state.available;
    const info=state.available?state.identity?localText("At launch City check-in Microsoft Store. Only confirmed additions are available in the game."):
      localText("Launcher launched outside package Microsoft Store. In this installation City Can’t confirm a license.Selection will be retained for launch with access to the store."):
      localText("Licenses are required to be verified City 1.4.0.3 or newer.");
    store.replaceChildren(h("div",{class:"ve-copy"},h("strong",{},localText("Extensions at launch")),
      h("small",{class:state.identity?"":"ve-missing"},info)));
    for(const [key,name] of [["ultimateEdition","Ultimate Edition"],["viceCityPack",localText("Set «Vice City»")]]){
      const sw=ui.toggle({checked:state[key],disabled:blocked||!state.available,ariaLabel:localText("Request · ")+name,onChange:async on=>{
        store.inert=true;
        try{
          saved=await api.post(route,{action:"store",root:state.root,
            ultimateEdition:state.ultimateEdition,viceCityPack:state.viceCityPack,[key]:on});
          if(!signal.aborted){renderStore();ctx.toast(on?localText("Request saved, valid license required."):localText("Request offline."),"ok");}
        }finally{store.inert=false;}
      }});
      store.append(h("div",{class:"ve-row"},h("div",{class:"ve-copy"},h("strong",{},name),
        h("small",{},state[key]?state.identity?localText("Check at launch"):localText("Request included · rights not confirmed"):localText("Off"))),sw));
    }
  }
  renderStore();
  body.append(store,profiles);
  let pending=false;
  async function save(action){
    if(pending||blocked)return false;
    pending=true;fields.inert=true;
    try{
      const answer=await api.post(route,{action,ultimateEdition:ultimate,viceCityPack:vice});
      if(answer.cancelled)return false;
      saved=answer;
      if(signal.aborted)return true;
      if(action==="select")dialog.close(true);
      else paint();
      ctx.toast(action==="unbind"?localText("Folder untied"):action==="select"?localText("Profile saved"):localText("Profile folder saved"),"ok");
      await ctx.refresh();
      await changed(saved);
      return true;
    }finally{pending=false;fields.inert=false;}
  }
  paint();
  if(!blocked)fields.append(button({label:localText("Select a profile"),size:"s",onClick:()=>save("select")}));
  const dialog=ui.modal({title:localText("Editions and bundles"),icon:"package",body,class:"edition-modal",
    actions:[{label:localText("Ready"),kind:"primary"}]});
  const close=()=>dialog.close();
  signal.addEventListener("abort",close,{once:true});
  try{await dialog.open();}finally{signal.removeEventListener("abort",close);}
}

export function editionLabel(data){
  if(!data||(!data.ultimateEdition&&!data.viceCityPack))return localText("Editions and bundles");
  return localText("Profile · ")+[data.ultimateEdition?"Ultimate Edition":"",data.viceCityPack?"Vice City Pack":""].filter(Boolean).join(" + ");
}
