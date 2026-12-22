#define STORY_TEST
#include "story.cpp"
#include <cassert>
#include "banner.h"
#include <memory>
using namespace Gdiplus;
namespace {
Graphics* canvas=nullptr;
PrivateFontCollection* fonts=nullptr;
std::wstring wide(const char* s) {
    int n=MultiByteToWideChar(CP_UTF8,0,s,-1,nullptr,0);
    std::wstring str(n,0);
    MultiByteToWideChar(CP_UTF8,0,s,-1,str.data(),n);
    return str;
}
Color rgb(uint32_t rgba){return Color((rgba>>8)|(rgba<<24));}
float px(float x){return (x-.025f)*1920.f;}
float py(float y){return (y-.05f)*1080.f;}
}
void drawLine(float a,float b,float x,float y,float width,uint32_t c) {
    if(!canvas) return;
    Pen p(rgb(c),width*1080.f);
    p.SetStartCap(LineCapRound); p.SetEndCap(LineCapRound);
    canvas->DrawLine(&p,px(a),py(b),px(x),py(y));
}
void drawImage(int,float a,float b,float width,float height,float) {
    if(!canvas) return;
    Image img(L"mods/Story/Banner.png");
    canvas->SetInterpolationMode(InterpolationModeHighQualityBicubic);
    canvas->DrawImage(&img,RectF(px(a),py(b),width*1920,height*1080));
}
void drawGradient(float x,float y,float width,float height,uint32_t c,uint32_t d,int,float radius,float line) {
    if(!canvas) return;
    RectF box(px(x),py(y),width*1920,height*1080);
    GraphicsPath path;
    float dia=std::min({radius*2160,box.Width,box.Height});
    if (dia>0) {
        path.AddArc(box.X,box.Y,dia,dia,180.f,90.f);
        path.AddArc(box.GetRight()-dia,box.Y,dia,dia,270.f,90.f);
        path.AddArc(box.GetRight()-dia,box.GetBottom()-dia,dia,dia,0.f,90.f);
        path.AddArc(box.X,box.GetBottom()-dia,dia,dia,90.f,90.f);
        path.CloseFigure();
    } else path.AddRectangle(box);
    if (line>0) {
        Pen pen(rgb(c),line*1080); canvas->DrawPath(&pen,&path);
    } else {
        LinearGradientBrush brush(box,rgb(c),rgb(d),LinearGradientModeVertical);
        canvas->FillPath(&brush,&path);
    }
}
float getTextWidthFont(const char* s,float size,int font) {
    if(!canvas) return 0;
    Font face(font?L"Inter SemiBold":L"Inter",size*1080,FontStyleRegular,UnitPixel,fonts);
    RectF out;
    canvas->MeasureString(wide(s).c_str(),-1,&face,PointF(0.f,0.f),StringFormat::GenericTypographic(),&out);
    return out.Width/1920;
}
void drawTextFont(const char* s,float x,float y,float size,uint32_t color,int align,int font) {
    if(!canvas) return;
    Font face(font?L"Inter SemiBold":L"Inter",size*1080,FontStyleRegular,UnitPixel,fonts);
    SolidBrush brush(rgb(color));
    float offset=getTextWidthFont(s,size,font)*960.f*align;
    canvas->DrawString(wide(s).c_str(),-1,&face,PointF(px(x)-offset,py(y)),StringFormat::GenericTypographic(),&brush);
}
void preview(const wchar_t* path) {
    Bitmap picture(420,static_cast<int>(story::Panel{}.height()),PixelFormat32bppARGB);
    Graphics gfx(&picture);
    gfx.SetSmoothingMode(SmoothingModeAntiAlias);
    gfx.SetTextRenderingHint(TextRenderingHintAntiAliasGridFit);
    PrivateFontCollection faces;
    assert(faces.AddFontFile(L"mods/Story/Inter-Regular.ttf")==Ok);
    assert(faces.AddFontFile(L"mods/Story/Inter-SemiBold.ttf")==Ok);
    canvas=&gfx; fonts=&faces; story::bold=1;
    story::Panel{}.paint();
    canvas=nullptr; fonts=nullptr;
    const CLSID png={0x557cf406,0x1a04,0x11d3,{0x9a,0x73,0x00,0x00,0xf8,0x1e,0xf3,0x2e}};
    assert(picture.Save(path,&png,nullptr)==Ok);
}
int main() {
    GdiplusStartupInput startup;
    ULONG_PTR token;
    assert(GdiplusStartup(&token,&startup,nullptr)==Ok);
    assert(banner::build());
    story::header=0;
    using namespace story;
    using namespace fixture;
    {
        Menu trial;
        trial.maybeSave(100);
        trial.maybeSave(179000);
        fighting=true; trial.maybeSave(190000);
        fighting=false; fixture::saving=1; trial.maybeSave(200000);
        fixture::saving=0; flow.busy=TRUE; trial.maybeSave(210000);
        assert(!autosaves);
        flow.busy=FALSE; trial.maybeSave(220000); trial.maybeSave(230000);
        assert(autosaves==1);
        trial.autosave=0; trial.maybeSave(500000);
        assert(autosaves==1);
    }
    {
        // An overdue save through ten minutes of a mission, at 15 frames a second: the search of the script heaps
        // (200 ms) stood in 84 of these frames before, once every five seconds.
        Menu trial;
        flow.busy=TRUE; flowCost=200; flowSearches=0;
        const int saved=autosaves;
        for(Time at=100;at<780000;at+=66) trial.maybeSave(at);
        assert(flowSearches>=4 && flowSearches<=6);
        assert(logged.find("story flow 200 ms")!=std::string::npos);
        // Not searched at all while something cheap says no.
        flowSearches=0; fighting=true;
        for(Time at=780000;at<1200000;at+=66) trial.maybeSave(at);
        assert(flowSearches==0);
        // The fight over (its checks were cheap), the save is asked for within the usual five seconds, once.
        fighting=false; flow.busy=FALSE;
        for(Time at=1200000;at<1206000;at+=66) trial.maybeSave(at);
        assert(autosaves==saved+1);
        flowCost=0;
        assert(Menu::pauseAfter(5000,0)==5000 && Menu::pauseAfter(5000,80)==48000 && Menu::pauseAfter(5000,900)==180000);
    }
    assert(cash(1000000)=="$1,000,000" && cash(-1)=="Unavailable");
    Time now=100;
    auto key=[&](DWORD vk) {
        keyboard(vk,1,0,FALSE,FALSE,FALSE,FALSE);
        tick(++now);
        keyboard(vk,1,0,FALSE,FALSE,TRUE,TRUE);
    };
    keyboard(VK_F4,1,0,FALSE,TRUE,FALSE,FALSE); tick(now); assert(!owner);
    settings=CreateEventW(nullptr,TRUE,TRUE,nullptr);
    key(VK_F4); assert(!owner); ResetEvent(settings);
    key(VK_F4); assert(owner && menu.tab==Home); preview(L"F4.png");
    key(VK_NUMPAD8); assert(menu.row==length(pages));
    key(VK_UP); key(VK_RETURN); assert(menu.tab==Preferences);
    key(VK_RIGHT); assert(menu.dockRight); key(VK_LEFT); assert(!menu.dockRight);
    key(VK_NUMPAD0); assert(menu.row==length(pages)-1 && menu.tab==Home);
    key(VK_F4); assert(!owner); key(VK_F4);
    key(VK_NUMPAD2); key(VK_NUMPAD5); assert(menu.tab==Money);
    key(VK_DOWN); preview(L"Money.png");
    key(VK_DOWN); key(VK_RETURN); assert(menu.armed && deposits==0); preview(L"Confirm.png");
    keyboard(VK_RETURN,2,0,FALSE,FALSE,TRUE,FALSE); tick(++now);
    assert(deposits==0);
    key(VK_ESCAPE); assert(!menu.armed && owner);
    key(VK_RETURN); now+=5100; key(VK_RETURN); assert(deposits==0);
    player={8,0}; key(VK_RETURN); assert(deposits==0);
    key(VK_RETURN); assert(deposits==1 && to==0 && lastAmount==10000);
    key(VK_DOWN); key(VK_RIGHT); key(VK_DOWN); key(VK_RIGHT); key(VK_DOWN);
    key(VK_RETURN); key(VK_RETURN); assert(deposits==2 && to==1 && lastAmount==50000);
    fixture::saving=1; key(VK_RETURN); key(VK_RETURN); assert(deposits==2 && !menu.armed); fixture::saving=0;
    known=false; key(VK_RETURN); assert(!menu.armed); known=true;
    key(VK_TAB); key(VK_DOWN); preview(L"Missions.png");
    key(VK_RETURN); assert(menu.armed && !skips);
    flow.ticking=FALSE; key(VK_RETURN); assert(!skips && !menu.armed);
    flow.ticking=TRUE; now+=1400; key(VK_RETURN); assert(menu.armed);
    node=0x82F71C77; key(VK_RETURN); assert(!skips && !menu.armed);
    node=0x92396B93; now+=1400; key(VK_RETURN); assert(!skips && !menu.armed);
    node=0x2BDCBCCF; now+=1400; key(VK_RETURN); key(VK_RETURN);
    assert(skips==1 && command=="pass 0x2BDCBCCF");
    key(VK_RETURN); assert(skips==1);
    key(VK_ESCAPE); assert(menu.tab==Home && menu.row==2); key(VK_UP); key(VK_UP); key(VK_RETURN); key(VK_RETURN); assert(health==200);
    key(VK_DOWN); key(VK_RETURN); assert(clears==1);
    key(VK_ESCAPE); for(int i=0;i<4;i++) key(VK_DOWN); key(VK_RETURN); assert(menu.tab==VehicleOptions); key(VK_RETURN); assert(repairs==1);
    key(VK_DOWN); key(VK_RETURN); assert(washes==1); key(VK_UP);
    top=false; key(VK_RETURN); assert(repairs==1); top=true;
    auto openPage=[&](int page,int index) {menu.open(page,++now); menu.row=index;};
    for(int i=0;i<length(styles);i++) for(int j=0;j<2;j++) assert(styleKey(i,j)!=0);
    for(auto idx:carGroups) assert(idx>=0 && idx<kVehicles.count && kVehicles.groups[idx].count>0);
    for(auto group:kWeapons) assert(group.count>0);
    openPage(PlayerOptions,2);
    key(VK_RETURN); assert(invincible && !damaged);
    key(VK_DOWN); key(VK_RETURN); assert(stamina);
    key(VK_DOWN); key(VK_RETURN); assert(quiet);
    preview(L"Player.png");
    openPage(Arsenal,2); key(VK_RETURN); assert(weaponCount==1 && weapon==kWeapons[0].weapons[0].key);
    key(VK_DOWN); key(VK_RETURN); assert(ammo); preview(L"Weapons.png");
    key(VK_F4); assert(!owner && ammo && invincible);
    player={11,0};now+=500;tick(now);assert(!ammo && !invincible && damaged && !quiet);
    key(VK_F4);
    openPage(Garage,1); key(VK_RIGHT); assert(menu.car==1);
    key(VK_UP); key(VK_RIGHT); assert(menu.car==0);
    key(VK_LEFT); key(VK_DOWN); preview(L"Garage.png");
    menu.row=3;key(VK_RETURN);key(VK_DOWN);key(VK_RETURN);
    assert(vehiclePresent && spawnCount==1);
    key(VK_RETURN); assert(spawnCount==1);
    openPage(VehicleOptions,3); key(VK_RETURN);assert(paint==paints[0]);
    vehiclePresent=false;
    openPage(World,6);key(VK_RIGHT);key(VK_DOWN);key(VK_RETURN);
    assert(hour==scenes[1].hour && minute==scenes[1].minute && weather!=0); preview(L"World.png");
    menu.row=5;key(VK_RETURN);assert(clockStopped);
    menu.row=8;key(VK_RETURN);assert(!clockStopped && !weather);
    menu.row=9;key(VK_RETURN);assert(lightning);
    openPage(Locations,2);key(VK_RETURN);assert(menu.travel.stored[0]);
    menu.row=0;marker=false;key(VK_RETURN);assert(!teleports);
    marker=true;key(VK_RETURN);assert(onHold && menu.travel.phase==Travel::Searching);
    auto step=[&](int ms){now+=ms;tick(now);};
    step(10); step(650); assert(menu.travel.phase==Travel::Landing && pos.z>11);
    step(10); step(650); assert(!onHold && menu.travel.hasLast && pos.x==250);
    menu.row=4;key(VK_RETURN);step(10);step(620);assert(pos.x==12 && !onHold);
    menu.row=0;wet=true;key(VK_RETURN);step(10);step(640);
    assert(menu.travel.phase==Travel::Returning && pos.x==12);
    step(10);step(620); wet=false;assert(!onHold);
    collision=false;key(VK_RETURN);step(9000);step(7000);
    assert(!onHold && pos.x==12);collision=true;
    openPage(Clothes,1); preview(L"Wardrobe.png");
    menu.row=4;key(VK_RETURN);auto saved=menu.wardrobe.slots[0];assert(saved);
    menu.row=2;key(VK_RETURN);assert(actors==1 && wearCount==1);
    auto original=menu.wardrobe.original;
    menu.row=5;key(VK_RETURN);assert(lastLook==saved);
    menu.row=6;key(VK_RETURN);assert(lastLook==original);
    openPage(Models,2); auto before=player;
    key(VK_RETURN);assert(menu.armed && player==before);key(VK_RETURN);
    assert(menu.model.active() && player!=before);
    key(VK_DOWN);key(VK_RETURN);assert(!menu.model.active() && player==before);
    key(VK_UP); key(VK_RETURN); key(VK_RETURN); assert(menu.model.active());
    pending=4;step(30);assert(!menu.model.active() && player==before);pending=0;
    grant=false;key(VK_RETURN);key(VK_RETURN);assert(!menu.model.active() && player==before && !onHold);grant=true;
    for(auto page:pages) {
        openPage(page,0);
        key(VK_UP); assert(menu.row==menu.count()-1);
        key(VK_DOWN); assert(menu.row==0);
        assert(Panel{}.height()<900);
    }
    openPage(Arsenal,3);
    key(VK_LEFT); assert(ammo); key(VK_RIGHT); assert(!ammo);
    openPage(Models,2); pending=1;key(VK_RETURN);key(VK_RETURN);assert(player==before && !onHold);
    pending=0;key(VK_RETURN);key(VK_RETURN);assert(menu.model.active());
    flow.ticking=FALSE;step(600);assert(!menu.model.active() && player==before); flow.ticking=TRUE;
    openPage(Clothes,4);key(VK_RETURN);auto savedBefore=menu.wardrobe.slots[0];assert(savedBefore);
    openPage(Models,2);grant=false;key(VK_RETURN);key(VK_RETURN);grant=true;
    assert(menu.wardrobe.slots[0]==savedBefore && !menu.model.active());
    openPage(Locations,0);key(VK_RETURN);key(VK_ESCAPE);step(1);step(620);assert(!onHold);
    openPage(Models,1);preview(L"Models.png");
    openPage(Locations,0);preview(L"Travel.png");
    menu.reset();
    SetEvent(settings); tick(++now); assert(!owner);
    ResetEvent(settings); key(VK_F4); key(VK_UP); assert(menu.row==length(pages));
    key(VK_RETURN); assert(!owner);
    key(VK_F4); key(VK_DOWN); key(VK_DOWN); key(VK_RETURN);
    flow.busy=TRUE; now+=1500; key(VK_DOWN); key(VK_RETURN);
    assert(skips==1 && !menu.armed);
    key(VK_F4); assert(!owner);
    CloseHandle(settings);
    GdiplusShutdown(token);
    std::puts("PASS: navigation, money, story, effects, spawns, weapons, paint, travel rollback, scenes, wardrobe, model return and F10 priority.");
}
