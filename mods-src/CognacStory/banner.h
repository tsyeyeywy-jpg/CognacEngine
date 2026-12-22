// Original vector header for the trainer. Rendered once when building, never on the game thread.
#pragma once
#include <cmath>
#include <random>
#include <gdiplus.h>
namespace banner {
using namespace Gdiplus;
static const CLSID png={0x557cf406,0x1a04,0x11d3,{0x9a,0x73,0x00,0x00,0xf8,0x1e,0xf3,0x2e}};
inline void palm(Graphics& g, float x, float y, float scale, float mirror) {
    auto save=g.Save();
    g.TranslateTransform(x,y);
    g.ScaleTransform(scale*mirror,scale);
    SolidBrush dark(Color(0xff110f24));
    GraphicsPath trunk;
    trunk.AddBezier(0.f,0.f,-11.f,22.f,-14.f,85.f,-9.f,150.f);
    trunk.AddLine(-9.f,150.f,-21.f,150.f);
    trunk.AddBezier(-21.f,150.f,-18.f,86.f,-16.f,17.f,-3.f,-1.f);
    trunk.CloseFigure(); g.FillPath(&dark,&trunk);
    // Leaflets follow the tangent of each arching frond.
    struct Frond {float x,y,h,b;};
    const Frond leaves[]={{-52,9,19,11},{-43,-22,13,8},{-20,-38,7,7},{14,-39,9,7},{42,-26,12,9},
                          {62,1,16,10},{55,26,21,13},{32,39,18,10},{-35,29,20,11},{2,43,12,7}};
    for(auto leaf:leaves) {
        auto pos=[&](float t){return PointF(t*leaf.x,t*leaf.y-leaf.h*4*t*(1-t));};
        for(int i=0;i<30;i++){
            float t=i/30.f;
            auto a=pos(t),b=pos(t+.056f);
            float side=leaf.x>0?1.f:-1.f;
            float s=leaf.b*(.35f+.65f*std::sin(3.14f*t))*(1-.50f*t);
            PointF blade[]={{a.X,a.Y-1.f},{b.X,b.Y-.4f},
                {a.X+side*(5+5*t),a.Y+s*(.76f+.12f*(i%3))},{a.X+side*1.7f,a.Y+s*.42f}};
            g.FillPolygon(&dark,blade,4);
        }
    }
    g.Restore(save);
}
inline bool build() {
    Bitmap image(1260,390,PixelFormat32bppARGB);
    Graphics g(&image); g.ScaleTransform(3.f,3.f); g.SetSmoothingMode(SmoothingModeAntiAlias);
    RectF all(0,0,420,130);
    LinearGradientBrush sky(all,Color(0xff442567),Color(0xfffa9970),LinearGradientModeVertical);
    Color colors[]={Color(0xff081e45),Color(0xff13558a),Color(0xff20bfc5),Color(0xffffbc68),Color(0xff302346)};
    float stops[]={0,.27f,.50f,.73f,1};
    sky.SetInterpolationColors(colors,stops,5);
    g.FillRectangle(&sky,all);
    auto rect=[&](float x,float y,float w,float h,ARGB col) {
        SolidBrush brush{Color(col)}; g.FillRectangle(&brush,x,y,w,h);
    };
    std::mt19937 rng(8732);
    for(int i=0;i<100;i++) {
        float t=static_cast<float>(rng()%90);
        rect(static_cast<float>(rng()%440)-20,t,static_cast<float>(rng()%53)+3,.45f+i%5*.18f,0x238dd6ef);
    }
    for(int i=44;i>22;i--) {
        SolidBrush glow(Color(0x08ffe787));
        g.FillEllipse(&glow,304.f-i,69.f-i,i*2.f,i*2.f);
    }
    SolidBrush sun(Color(0xffffe69a));
    g.FillEllipse(&sun,281,46,46,46);
    for(int i=0;i<6;i++) rect(279.f,65.f+i*4,51.f,0.65f+i*.28f,0x998ceffe);
    for(int layer=0;layer<2;layer++) {
        for(float x=0;x<420;) {
            float width=5.f+static_cast<float>(rng()%14);
            float height=4.f+static_cast<float>(rng()%18);
            if ((x<118 || x>315) && rng()%2) height+=static_cast<float>(rng()%35);
            float top=101-height;
            const auto col=layer ? 0xff09233b : 0xff497d86;
            rect(x,top,width,height,col);
            rect(x+width*.15f,top-3,width*.5f,4,col);
            if(rng()%3==0)rect(x+width*.4f,top-11,.7f,11,col);
            for(float j=x+1;j<x+width-1;j+=3) for(float k=top+2;k<99;k+=3)
                if(rng()%4==0)rect(j,k,1.25f,.9f,layer?0xafffa281:0x8affbe87);
            x+=width+(rng()%3);
        }
    }
    LinearGradientBrush sea(RectF(0,99,420,32),Color(0xff126079),Color(0xff131225),LinearGradientModeVertical);
    g.FillRectangle(&sea,0,99,420,32);
    for(int i=0;i<350;i++){
        int x=static_cast<int>(rng()%430);
        rect(static_cast<float>(x),100.f+static_cast<float>(rng()%30),2.f+static_cast<float>(rng()%16),.75f,
             std::abs(x-300)<28?0xcfff9e6f:0x5564bad1);
    }
    palm(g,14,55,.65f,-1);
    palm(g,405,56,.65f,1);
    palm(g,54,18,1.19f,1);
    palm(g,357,29,1.f,-1);
    // Draw a slanted, outlined wordmark. Only the resulting artwork ships.
    FontFamily script(L"Brush Script MT"), fallback(L"Segoe Script");
    GraphicsPath title;
    title.AddString(L"Cognac",-1,script.IsAvailable()?&script:&fallback,FontStyleRegular,100,PointF(0.f,0.f),StringFormat::GenericTypographic());
    RectF bounds; title.GetBounds(&bounds);
    if(bounds.Width<=0) return false;
    Matrix transform(227.f/bounds.Width,-.045f,0,79.f/bounds.Height,0,0);
    title.Transform(&transform); title.GetBounds(&bounds);
    Matrix placement; placement.Translate((420-bounds.Width)*.5f-bounds.X,11.f-bounds.Y);
    title.Transform(&placement);
    auto state=g.Save();
    g.TranslateTransform(2.5f,4.f);
    Pen backdrop(Color(0xff160f2a),6.f); backdrop.SetLineJoin(LineJoinRound);
    g.DrawPath(&backdrop,&title); g.Restore(state);
    Pen outline(Color(0xff2a1331),4.f); outline.SetLineJoin(LineJoinRound); g.DrawPath(&outline,&title);
    LinearGradientBrush fill(RectF(0,4,420,98),Color(0xfffefbff),Color(0xffaaf5ff),LinearGradientModeVertical);
    g.FillPath(&fill,&title);
    GraphicsPath sub;
    FontFamily face(L"Arial");
    sub.AddString(L"T R A I N E R",-1,&face,FontStyleBold,14,PointF(0.f,0.f),StringFormat::GenericTypographic());
    sub.GetBounds(&bounds); Matrix move; move.Translate(210.f-bounds.Width/2-bounds.X,105.f-bounds.Y);
    sub.Transform(&move);
    g.DrawPath(&outline,&sub);
    SolidBrush cream(Color(0xffffefa6)); g.FillPath(&cream,&sub);
    rect(127,109,21,1.4f,0xffffd093); rect(272,109,21,1.4f,0xffffd093);
    return image.Save(L"mods/Story/Banner.png",&png,nullptr)==Ok;
}
}
