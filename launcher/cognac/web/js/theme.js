import {lang} from "./i18n.js";
import {h,button,modal} from "./ui.js";

const THEMES=[
  ["copper","Cognac","#0b0c0f","#15161b","cognac"],
  ["graphite","Графит","#101216","#1b1e24","green"],
  ["ocean","Океан","#081727","#112c44","cyan"],
  ["forest","Хвоя","#091b16","#15362c","green"],
  ["ember","Янтарь","#1b110d","#35241b","orange"],
  ["vice","Vice City","#181026","#342044","pink"],
  ["amethyst","Аметист","#120e26","#282045","violet"],
  ["black","Чёрный","#030405","#111214","gold"],
  ["wine","Вишня","#1f0e14","#3e1a27","red"]
];
const COLORS={
  cognac:"#ff503b",violet:"#af82ff",pink:"#ff68b5",cyan:"#22d3ee",green:"#67e0b0",
  orange:"#ff8a3d",gold:"#ffce57",red:"#ff6c77",blue:"#61a2ff"
};
const custom=v=>/^#[\da-f]{6}$/i.test(v||"");
const channels=v=>[1,3,5].map(i=>parseInt(v.slice(i,i+2),16));
function contrast(color){
  const [r,g,b]=channels(color).map(n=>n<=10?n/3294.6:((n/255+.055)/1.055)**2.4);
  return .2126*r+.7152*g+.0722*b>.179?"#07090c":"#ffffff";
}
let preview=null;
const label=(en,ru)=>lang==="ru"?ru:en;
function applyCursor(root,color){
  if(root.dataset.cursor!=="accent" || root.style.getPropertyValue("--cursor-color")===color)return;
  const pointer=(d,shine,x,y,fallback)=>{
    const svg='<svg xmlns="http://www.w3.org/2000/svg" width="32" height="32" viewBox="0 0 32 32">'+
      '<path d="'+d+'" fill="#05060b" stroke="#05060b" stroke-width="4" stroke-linejoin="round" opacity=".84"/>'+
      '<path d="'+d+'" fill="'+color+'" stroke="white" stroke-width="1.35" stroke-linejoin="round"/>'+
      '<path d="'+shine+'" fill="white" opacity=".55"/></svg>';
    return 'url("data:image/svg+xml,'+encodeURIComponent(svg)+'") '+x+' '+y+', '+fallback;
  };
  root.style.setProperty("--cursor-color",color);
  root.style.setProperty("--ce-arrow",pointer("M3 2.5 24 16l-9 1.3 4.5 9-4.8 2.2-4.1-9.4L4 26Z","M5 6 15 14 6 10Z",3,3,"auto"));
  root.style.setProperty("--ce-hand",pointer("M11 16V5a2.5 2.5 0 0 1 5 0v7c1.8-2.6 4.4-1.4 4.6 1 2-2.1 4.2-.4 4.2 1.6 1.6-1 3.5.3 3.3 2.8L27 24l-2 4H12L4 18c-1.8-2.6 1.4-5 3.6-3.1L11 18Z","M12.4 5a1.1 1.1 0 0 1 2.2 0l-1.1 9Z",13,3,"pointer"));
}
export function renderStyle(look){
  const root=document.documentElement, d=root.dataset;
  const v=preview||look;
  d.cursor=v.cursor||"accent";
  d.fontSet=v.font_set||"manrope";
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
    applyCursor(root,color);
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
  const fields=["theme","accent","custom_color","button_color","button_shape","button_fill","font_set","cursor"];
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
    row("Акцент",h("div",{class:"theme-swatches"},original.accents.map(({id,name})=>{
      const dot=choice("accent",id,name,"","theme-dot");dot.style.setProperty("--dot",COLORS[id]);return dot;
    })),picker("custom_color","Свой цвет")),
    row("Цвет кнопок",picker("button_color","Выбрать цвет"),
      choice("button_color","","Как акцент","Как акцент","theme-option")),
    row("Форма",group("button_shape",[["square","Прямые"],["soft","Мягкие"],["pill","Круглые"]])),
    row("Заливка",group("button_fill",[["solid","Сплошная"],["tint","Тонировка"],["outline","Контур"]])),
    row(label("Interface font","Шрифт интерфейса"),group("font_set",[["manrope","Manrope"],["onest","Onest"]])),
    row(label("Cursor","Курсор"),group("cursor",[
      ["accent",label("Accent color","Цвет акцента")],["system",label("Windows","Системный")]])));
  function paint(){
    for(const update of options)update();
    renderStyle(value);
  }
  const dialog=modal({title:"Оформление",icon:"palette",class:"theme-modal",body,actions:[
    {label:"Сбросить",kind:"ghost",onClick:()=>{
      Object.assign(value,{accent:"cognac",theme:"copper",custom_color:"",button_color:"",button_fill:"solid",button_shape:"soft",cursor:"accent",font_set:"manrope"});
      paint();return false;
    }},
    {label:"Отмена"},
    {label:"Сохранить",kind:"primary",value:true,onClick:async()=>{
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
