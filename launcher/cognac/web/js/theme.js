import {t as localText} from "./i18n.js";
import {h,button,modal} from "./ui.js";

const THEMES=[
  ["copper","Marina","#0b141c","#12212c","cognac"],
  ["graphite",localText("Graphite"),"#101216","#1b1e24","green"],
  ["ocean",localText("Ocean"),"#081727","#112c44","cyan"],
  ["forest",localText("Pine"),"#091b16","#15362c","green"],
  ["ember",localText("Amber"),"#1b110d","#35241b","orange"],
  ["vice","Vice City","#181026","#342044","pink"],
  ["amethyst",localText("Amethyst"),"#120e26","#282045","violet"],
  ["black",localText("Black"),"#030405","#111214","gold"],
  ["wine",localText("Cherry"),"#1f0e14","#3e1a27","red"]
];
const COLORS={
  cognac:"#7de0cb",violet:"#af82ff",pink:"#ff68b5",cyan:"#22d3ee",green:"#67e0b0",
  orange:"#ff8a3d",gold:"#ffce57",red:"#ff6c77",blue:"#61a2ff"
};
const custom=v=>/^#[\da-f]{6}$/i.test(v||"");
const channels=v=>[1,3,5].map(i=>parseInt(v.slice(i,i+2),16));
function contrast(color){
  const [r,g,b]=channels(color).map(n=>n<=10?n/3294.6:((n/255+.055)/1.055)**2.4);
  return .2126*r+.7152*g+.0722*b>.179?"#07090c":"#ffffff";
}
let preview=null;
export function renderStyle(look){
  const root=document.documentElement, d=root.dataset;
  const v=preview||look;
  if(v.theme){
    const [name,,base,panel]=THEMES.find(t=>t[0]===v.theme)||THEMES[0];
    d.theme=name;
    root.style.setProperty("--bg",base);
    root.style.setProperty("--panel",panel);
  }
  if(v.button_shape)d.buttonShape=v.button_shape;
  if(v.button_fill)d.buttonFill=v.button_fill;
  if(v.accent&&COLORS[v.accent]){
    d.accent=v.accent;
    const color=custom(v.custom_color)?v.custom_color:COLORS[v.accent];
    root.style.setProperty("--accent-rgb",channels(color).join(" "));
    root.style.setProperty("--on-accent",contrast(color));
  }
  if("button_color" in v){
    if(custom(v.button_color)){
      root.style.setProperty("--button-color",v.button_color);
      root.style.setProperty("--button-ink",contrast(v.button_color));
    }else{
      root.style.removeProperty("--button-color");
      root.style.removeProperty("--button-ink");
    }
  }
}

export async function editTheme(api,refresh){
  if(preview||document.querySelector(".theme-modal"))return;
  const original=await api.get("/api/appearance/prefs");
  if(preview)return;
  const fields=["theme","accent","custom_color","button_color","button_shape","button_fill"];
  const value=Object.fromEntries(fields.map(k=>[k,original.prefs[k]||""]));
  const body=h("div",{class:"theme-editor"}),options=[],tiles=h("div",{class:"theme-tiles"});
  function choice(field,key,title,children,cls){
    const btn=h("button",{type:"button",class:cls,title,"aria-label":title,"data-key":key,
      onclick:()=>{
        value[field]=key;
        if(field==="theme"){
          value.accent=THEMES.find(v=>v[0]===key)[4];
          value.custom_color=value.button_color="";
        }
        if(field==="accent")value.custom_color="";
        paint();
      }},children);
    options.push(()=>btn.setAttribute("aria-pressed",String(value[field]===key&&!(field==="accent"&&value.custom_color))));
    return btn;
  }
  for(const [key,title,bg,panel,accent] of THEMES){
    const view=h("span",{class:"theme-example",style:{"--thumb-bg":bg,"--thumb-panel":panel,"--thumb-accent":COLORS[accent]}},
      h("i"),h("b"),h("em"));
    tiles.append(choice("theme",key,title,[view,h("span",{},title)],"theme-choice"));
  }
  const row=(name,...items)=>h("div",{class:"theme-line"},h("strong",{},name),...items);
  const picker=(key,name)=>{
    const input=h("input",{type:"color","aria-label":name,oninput:e=>{value[key]=e.target.value;paint();}});
    const text=h("span");
    options.push(()=>{
      input.value=value[key]||value.custom_color||COLORS[value.accent];
      text.textContent=value[key]?value[key].toUpperCase():name;
    });
    return h("label",{class:"theme-color",title:name},input,text);
  };
  const group=(field,values)=>h("div",{class:"theme-group"},
    values.map(([key,name])=>choice(field,key,name,name,"theme-option")));
  body.append(tiles,
    row(localText("Accentuate"),h("div",{class:"theme-swatches"},original.accents.map(({id,name})=>{
      const dot=choice("accent",id,name,"","theme-dot");dot.style.setProperty("--dot",COLORS[id]);return dot;
    })),picker("custom_color",localText("Your color"))),
    row(localText("Color buttons"),picker("button_color",localText("Choose a color")),
      choice("button_color","",localText("Like an accent"),localText("Like an accent"),"theme-option")),
    row(localText("Form"),group("button_shape",[["square",localText("Straight")],["soft",localText("Soft")],["pill",localText("Round")]])),
    row(localText("Pouring"),group("button_fill",[["solid",localText("It’s solid")],["tint",localText("Thinning")],["outline",localText("Contour")]])));
  function paint(){
    for(const update of options)update();
    renderStyle(value);
  }
  const dialog=modal({title:localText("Appearance"),icon:"palette",class:"theme-modal",body,actions:[
    {label:localText("Drop it"),kind:"ghost",onClick:()=>{
      Object.assign(value,{accent:"cognac",theme:"copper",custom_color:"",button_color:"",button_fill:"solid",button_shape:"soft"});
      paint();return false;
    }},
    {label:localText("Cancellation")},
    {label:localText("Save"),kind:"primary",value:true,onClick:async()=>{
      const answer=await api.post("/api/appearance/set",value);
      Object.assign(value,answer.look);
    }}
  ]});
  preview=value;
  let saved=false;
  try{paint(); saved=await dialog.open();}
  finally{
    preview=null;
    renderStyle(saved?value:original.look);
  }
  if(saved)await refresh();
}
