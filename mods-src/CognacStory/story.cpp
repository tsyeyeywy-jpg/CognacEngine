// Cognac Trainer | Optional single-player plugin for ViceHook 0.28.1
#define NOMINMAX
#include <windows.h>
#include <algorithm>
#include <array>
#include <cstdio>
#include <cstdint>
#include <string>
#include <vector>
#include <cstring>
#include <cmath>
#include "spawnlist.h"
#include "weaponlist.h"
#include "storylist.h"
#ifndef STORY_TEST
#include "main.h"
#include "natives.h"
#else
#include "fake.h"
#endif

namespace story {
using std::string;
using Time = ULONGLONG;
// Milliseconds for measuring what a call cost (GetTickCount64 moves in steps of 16).
#ifndef STORY_TEST
Time ticksNow() {
    LARGE_INTEGER at{}, rate{};
    QueryPerformanceCounter(&at); QueryPerformanceFrequency(&rate);
    return static_cast<Time>(at.QuadPart*1000/rate.QuadPart);
}
#else
Time ticksNow() { return fixture::clock; }
#endif
constexpr int block = VH_BLOCK_KEYBOARD | VH_BLOCK_PAD_NAV | VH_BLOCK_MOUSE;
enum Page { Home, Money, Missions, PlayerOptions, VehicleOptions, Preferences, Garage, Arsenal, Locations, World, Clothes, Models };
constexpr Page pages[]={PlayerOptions,Money,Missions,Garage,VehicleOptions,Arsenal,Locations,World,Clothes,Models,Preferences};
constexpr const char* headings[]={"MAIN MENU","MONEY","MISSIONS","PLAYER","WORKSHOP","PREFERENCES","SPAWNER","WEAPONS","TELEPORT","WORLD","WARDROBE","MODELS"};
constexpr const char* themes[]={"Lagoon","Sunset","Mint","Orchid"};
constexpr uint32_t accents[]={0x62E3FFFF,0xFF925FFF,0x59E7C2FF,0xCF9DFFFF};
int header=-1;
constexpr const char* accounts[] = {"Wallet", "Stash", "Checking"};
constexpr int destinations[] = {VH_MONEY_WALLET, VH_MONEY_STASH, VH_MONEY_CHECKING};
constexpr int amounts[] = {1000, 10000, 50000, 100000, 250000, 500000, 1000000};
constexpr uint32_t ink = 0xF8F5FAFF, muted = 0xEBECF2FF;
constexpr uint32_t gold = 0xFFCA63FF, green = 0x5CE8B1FF;
HMODULE self{};
HANDLE settings{};
int owner{}, regular{}, bold{};
unsigned pressed{};
enum Command : unsigned { Toggle=1, Back=2, Accept=4, Up=8, Down=16, Left=32, Right=64, Next=128, Prev=256, Hide=512 };

void keyboard(DWORD key, WORD, BYTE, BOOL, BOOL alt, BOOL repeat, BOOL up) {
    if (up || repeat || alt) return;
    if (key == VK_F4) { pressed |= Toggle; return; }
    if (!owner) return;
    switch (key) {
        case VK_F10: pressed |= Hide; break;
        case VK_ESCAPE: case VK_NUMPAD0: case VK_GAMEPAD_B: pressed |= Back; break;
        case VK_RETURN: case VK_NUMPAD5: case VK_GAMEPAD_A: pressed |= Accept; break;
        case VK_UP: case VK_NUMPAD8: case VK_GAMEPAD_DPAD_UP: pressed |= Up; break;
        case VK_DOWN: case VK_NUMPAD2: case VK_GAMEPAD_DPAD_DOWN: pressed |= Down; break;
        case VK_LEFT: case VK_NUMPAD4: case VK_GAMEPAD_DPAD_LEFT: pressed |= Left; break;
        case VK_RIGHT: case VK_NUMPAD6: case VK_GAMEPAD_DPAD_RIGHT: pressed |= Right; break;
        case VK_TAB: case 'E': case VK_GAMEPAD_RIGHT_SHOULDER: pressed |= Next; break;
        case 'Q': case VK_GAMEPAD_LEFT_SHOULDER: pressed |= Prev; break;
    }
}

string cash(int64_t value) {
    if (value < 0) return "Unavailable";
    string s = std::to_string(value);
    for (int i = static_cast<int>(s.size())-3; i > 0; i-=3) s.insert(i, ",");
    return "$" + s;
}

int cycle(int value, int by, int n) { return n ? (value + n + by) % n : 0; }
bool supported() { return gameStoryKnown() && getGameVersion()==1794606036u; }

}
#include "features.h"
namespace story {
struct Menu {
    int tab=Home, theme=0, row=0, account=0, amount=1, mission=0;
    std::vector<const StoryMission*> offered;
    string message, flowNote;
    Time validUntil=0, refreshed=0;
    int64_t balance=-1;
    uint32_t confirmedNode=0;
    int confirmedAccount=-1, confirmedAmount=0;
    Ped confirmedPed{};
    bool armed=false, dockRight=false, condensed=false, hints=true;
    static constexpr int intervals[]={0,3,5,10};
    int autosave=1;
    Time saveDue=0, checkSave=0;
    Ped savePlayer{};
    void deferSave(Time now) {
        saveDue=now+Time(intervals[autosave])*60000;
        checkSave=now+5000;
    }
    uint32_t color=muted;

    void say(string text="", uint32_t tint=muted) {
        armed=false;
        message=std::move(text);
        color=tint;
    }
    uint32_t selected() const {
        return offered.empty() ? 0 : offered[mission]->node;
    }
    void scan() {
        const auto keep=selected();
        offered.clear();
        mission=0;
        VhFlow flow{};
        if (!supported()) flowNote="This game build has no story support.";
        else if (!getFlowState(&flow)) flowNote="Waiting for story mode to load.";
        else if (!flow.running || !flow.ticking || flow.busy) flowNote="Return to free roam to skip a mission.";
        else {
            std::array<uint32_t, 1024> ids{};
            int n=getFlowActiveNodes(ids.data(),static_cast<int>(ids.size()));
            if (n<0 || n>static_cast<int>(ids.size())) flowNote="The mission list is unavailable.";
            else {
                for (const auto& m : kStory) {
                    if (!m.title[0] || std::strcmp(m.kind,"Story") != 0 || m.selfStart) continue;
                    if (std::find(ids.begin(),ids.begin()+n,m.node)==ids.begin()+n) continue;
                    if (m.node==keep) mission=static_cast<int>(offered.size());
                    offered.push_back(&m);
                }
                flowNote=offered.empty() ? "No skippable story missions are available." : "Select an available story mission.";
            }
        }
        if (armed && keep!=selected()) say("Mission list changed. Select again.",gold);
    }
    void refresh(Time now) {
        if (tab==Missions) scan();
        if (tab==Money) balance=supported()?moneyGet(destinations[account]):-1;
        refreshed=now+1200;
    }
    Ped player() {
        if (!supported()) { say("Requires the supported story build (1.0.2.1).",gold); return {}; }
        auto ped=PLAYER::PLAYER_PED_ID();
        if (!ped.valid() || !ENTITY::DOES_ENTITY_EXIST(ped) || CAM::IS_SCREEN_FADED_OUT()
            || PED::IS_PED_DEAD_OR_DYING(ped,FALSE) || !PLAYER::IS_PLAYER_PLAYING(PLAYER::GET_PLAYER_INDEX())) {
            say("Wait until your character is playable.",gold);
            return {};
        }
        if (saving()) {
            say("Wait for autosave to finish and try again.",gold);
            return {};
        }
        return ped;
    }
    Effects effects;
    Wardrobe wardrobe;
    Travel travel;
    Sky sky;
    Model model;
    // Request the game's own free-roam autosave on the script fiber.
    // Never write game data here or overlap a mission, model swap or travel.
    // roaming() searches the script heaps: 80 to 200 ms a call in the city. An overdue save asked every five
    // seconds and froze the game each time (46 long frames in one 12 minute run). So the cheap reasons to wait come
    // first, the search last, and a check that took long is made that much less often.
    static constexpr Time costShare=600, longestPause=180000;
    static Time pauseAfter(Time pause,Time cost) {
        return std::max(pause,std::min(cost*costShare,longestPause));
    }
    int slowChecks=0;
    void maybeSave(Time now) {
        if(!autosave || now<checkSave) return;
        const Time before=ticksNow();
        const char* slowest="";
        Time slowestCost=0;
        auto step=[&](const char* name,auto call) {
            const Time at=ticksNow();
            const auto result=call();
            const Time cost=ticksNow()-at;
            if(cost>slowestCost) { slowestCost=cost; slowest=name; }
            return result;
        };
        checkSave=now+5000;
        askSave(now,step);
        const Time cost=ticksNow()-before;
        checkSave=now+pauseAfter(checkSave>now?checkSave-now:0,cost);
        if(cost>=20 && slowChecks<12) {
            ++slowChecks;
            char line[160];
            std::snprintf(line,sizeof line,"autosave check: %llu ms, of them %s %llu ms; next in %llu s",
                static_cast<unsigned long long>(cost),slowest,static_cast<unsigned long long>(slowestCost),
                static_cast<unsigned long long>((checkSave-now)/1000));
            logLine(line);
        }
    }
    template<class Step> void askSave(Time now,Step&& step) {
        if(!supported() || model.active() || travel.phase!=Travel::Idle || owner ||
           (settings && WaitForSingleObject(settings,0)==WAIT_OBJECT_0)) return;
        const auto ped=PLAYER::PLAYER_PED_ID();
        if(!exists(ped) || PED::IS_PED_DEAD_OR_DYING(ped,FALSE) || CAM::IS_SCREEN_FADED_OUT()
           || !PLAYER::IS_PLAYER_PLAYING(PLAYER::GET_PLAYER_INDEX())) {
            savePlayer={};
            return;
        }
        if(ped!=savePlayer || !saveDue) {
            savePlayer=ped;
            deferSave(now);
            return;
        }
        if(now<saveDue) return;
        if(step("wanted level",[&]{return PLAYER::GET_PLAYER_WANTED_LEVEL(ped)>0;})
           || step("shooting",[&]{return PED::IS_PED_SHOOTING(ped)!=FALSE;})
           || step("reloading",[&]{return PED::IS_PED_RELOADING(ped)!=FALSE;})
           || step("in combat",[&]{return PED::IS_PED_IN_COMBAT(ped,{})!=FALSE;})
           || step("save status",[&]{return saving();})
           || step("story flow",[&]{return !roaming();})) return;
        if(step("the save's request",[&]{return _UNNAMED::_0xC558FB942845F764()!=FALSE;})) deferSave(now);
        else checkSave=now+30000;
    }
    int carGroup=0,car=0,gunGroup=0,gun=0,paint=0,spawnDistance=1;
    bool seat=false;
    Vehicle recent{};
    const SpawnGroup& cars() const { return kVehicles.groups[carGroups[carGroup]]; }
    const WeaponGroup& guns() const { return kWeapons[gunGroup]; }
    void releaseCar() {
        if(exists(recent)) {
            alignas(16) Vehicle prev=recent;
            ENTITY::SET_VEHICLE_AS_NO_LONGER_NEEDED(reinterpret_cast<Any>(&prev));
        }
        recent={};
    }
    void reset() {
        effects.release(); sky.release(); travel.cancel();
        wardrobe.reset(); releaseCar();
        if(model.active() && !model.back(false)) {
            model.park(false); holdGameSaves(0);
        }
    }
    void advance(Time now) {
        if(!effects.subject.valid() && !model.active() && travel.phase==Travel::Idle) return;
        if(!supported()) return;
        if(auto notice=travel.update(now)) say(notice);
        effects.apply(now);
        if(!model.active()) return;
        auto pending=holdGameSaves(12000);
        if(now<model.check && pending==0) return;
        model.check=now+500;
        Ped current=PLAYER::PLAYER_PED_ID();
        if(!current.valid()) return;
        VhFlow flow{};
        const bool storyEvent=getFlowState(&flow) && (!flow.running || !flow.ticking || flow.busy);
        if(current!=model.created || pending!=0 || !exists(model.home) || storyEvent) {
            travel.cancel(); effects.release(); wardrobe.reset();
            bool restored=model.back();
            say(restored?"Back to your character for story progress.":"Return to your character before saving.",gold);
        }
    }
    void result(bool ok,const char* success,const char* fail) {
        say(ok?success:fail,ok?green:gold);
    }
    bool adjust(int delta,Time now) {
        auto spin=[delta](int& value,int n){value=cycle(value,delta,n);};
        switch(tab) {
            case Money:
                if(row==0) {spin(account,3); refresh(now);}
                else if(row==1) spin(amount,length(amounts)); else return false;
                return true;
            case Missions:
                if(row!=0) return false;
                spin(mission,static_cast<int>(offered.size())); return true;
            case Preferences:
                if(row==0) dockRight=!dockRight;
                if(row==1) spin(theme,length(themes));
                if(row==2) condensed=!condensed;
                if(row==3) hints=!hints;
                if(row==4) { spin(autosave,length(intervals)); deferSave(now); }
                return true;
            case Garage:
                if(row==0) {spin(carGroup,length(carGroups));car=0;}
                else if(row==1) spin(car,cars().count);
                else if(row==2) spin(spawnDistance,4);
                else if(row==3) seat=!seat;
                else return false;
                return true;
            case Arsenal:
                if(row==0) {spin(gunGroup,length(kWeapons));gun=0;}
                else if(row==1) spin(gun,guns().count);
                else return false;
                return true;
            case VehicleOptions:
                if(row!=2) return false;
                spin(paint,length(paints)); return true;
            case Locations:
                if(row!=1) return false;
                spin(travel.slot,3);return true;
            case World:
                if(row==0) spin(sky.weather,length(weatherIds));
                else if(row==2) spin(sky.hour,24);
                else if(row==3) sky.minute=cycle(sky.minute,delta*5,60);
                else if(row==6) spin(sky.scene,length(scenes));
                else return false;
                return true;
            case Clothes:
                if(row==0) spin(wardrobe.fit,2);
                else if(row==1) spin(wardrobe.style,length(styles));
                else if(row==3) spin(wardrobe.slot,3);
                else return false;
                return true;
            case Models:
                if(row==0) spin(model.fit,2);
                else if(row==1) spin(model.choice,length(styles));
                else return false;
                return true;
        }
        return false;
    }
    void trip(Ped ped,Time now) {
        if(!roaming()) return say("Travel is available in free roam.",gold);
        if(PED::IS_PED_IN_ANY_VEHICLE(ped,FALSE,FALSE,FALSE)) return say("Leave your vehicle before travel.",gold);
        auto current=ENTITY::GET_ENTITY_COORDS(ped,FALSE);
        if(!pointOk(current) || ENTITY::IS_ENTITY_IN_AIR(ped) || ENTITY::IS_ENTITY_IN_WATER(ped))
            return say("Stand on dry ground first.",gold);
        int i=travel.slot;
        if(row==2) {
            travel.stored[i]=true; travel.pins[i]=current;
            return say(string("Position saved to slot ")+slotNames[i]+".",green);
        }
        Vector3 point{};
        if(row==0) {
            if(!HUD::IS_WAYPOINT_ACTIVE()) return say("Place a waypoint on the map first.",gold);
            point=MAP::_GET_WAYPOINT_COORDS();
        } else if(row==3) {
            if(!travel.stored[i]) return say("Save a position in this slot first.",gold);
            point=travel.pins[i];
        } else {
            if(!travel.hasLast) return say("No previous trip yet.",gold);
            point=travel.last;
        }
        if(!pointOk(point) || (point.x==0 && point.y==0)) return say("Invalid destination.",gold);
        travel.start(ped,point,now,row==0);
        say("Loading ground… Press Esc to cancel.",gold);
    }
    void extra(Ped ped,Time now) {
        if(tab==PlayerOptions) {
            if(row==5) { effects.release(); return say("Player effects switched off.",green); }
            effects.toggle(ped,row==4?3:row-2); return;
        }
        if(tab==Arsenal) {
            if(row==3) { effects.toggle(ped,2); return; }
            if(model.active()) return say("Return to your own character first.",gold);
            result(giveWeapon(ped,guns().weapons[gun].key)!=0,"Weapon added.","Weapon unavailable or already owned.");
            return;
        }
        if(tab==Garage) {
            if(!roaming()) return say("Vehicle spawning needs free roam.",gold);
            if(row==5) {
                if(!exists(recent)) return say("Spawn a vehicle first.",gold);
                releaseCar(); return say("Vehicle released to the game.");
            }
            if(seat && PED::IS_PED_IN_ANY_VEHICLE(ped,FALSE,FALSE,FALSE)) return say("Get out of your current vehicle first.",gold);
            auto point=ENTITY::GET_OFFSET_FROM_ENTITY_IN_WORLD_COORDS(ped,{0,6.f+spawnDistance*4.f,.6f});
            alignas(16) Vehicle spawned{};
            if(!pointOk(point) || !spawnVehicle(cars().models[car].key,point,ENTITY::GET_ENTITY_HEADING(ped),&spawned) || !exists(spawned))
                return say("Spawn declined. Try another model or location.",gold);
            releaseCar(); recent=spawned;
            if(seat && PLAYER::PLAYER_PED_ID()==ped && !VEHICLE::GET_PED_IN_VEHICLE_SEAT(spawned,-1).valid())
                PED::SET_PED_INTO_VEHICLE(ped,spawned,-1);
            say("Vehicle spawned.",green); return;
        }
        if(tab==VehicleOptions) {
            auto vehicle=PED::GET_VEHICLE_PED_IS_USING(ped,FALSE);
            if(!exists(vehicle)) return say("Enter a vehicle first.",gold);
            result(vehiclePaintNearest(vehicle,1,paints[paint],nullptr,nullptr,nullptr)!=0,"Body paint applied.","Paint unavailable for this vehicle.");
            return;
        }
        if(tab==World) {
            if(row==1) sky.apply();
            if(row==4) sky.clock();
            if(row==5) {sky.frozen=!sky.frozen; CLOCK::PAUSE_CLOCK(sky.frozen,FALSE);}
            if(row==7) sky.preset();
            if(row==8) sky.release();
            if(row==9) MISC::FORCE_LIGHTNING_FLASH();
            return say("World settings requested.",green);
        }
        if(tab==Locations) return trip(ped,now);
        if(tab==Clothes) {
            if(!roaming()) return say("Change outfits in free roam.",gold);
            if(row==5 && (wardrobe.user!=ped || !wardrobe.slots[wardrobe.slot])) return say("Save a look in this slot first.",gold);
            if(row==6 && (!wardrobe.original || wardrobe.user!=ped)) return say("No outfit change to restore.",gold);
            result(wardrobe.work(ped,row),row==4?"Outfit saved for this session.":"Outfit applied.","Outfit not available for this character.");
            return;
        }
        if(tab==Models) {
            if(PED::IS_PED_IN_ANY_VEHICLE(ped,FALSE,FALSE,FALSE)) return say("Step out of the vehicle first.",gold);
            if(row==3) {
                if(!model.active()) return say("Already playing your own character.");
                effects.release(); wardrobe.reset();
                result(model.back(),"Original character restored.","Could not restore. Try again before saving.");return;
            }
            if(model.active()) return say("Restore the original character first.",gold);
            if(!armed || now>=validUntil || ped!=confirmedPed) {
                say("Save first. Enter again for a temporary model.",gold);
                armed=true; validUntil=now+5000; confirmedPed=ped; return;
            }
            effects.release();
            const bool switched=model.change(ped);
            if(switched) wardrobe.reset();
            result(switched,"Temporary model. Restore before saving.","Model requires free roam and a supported build.");
        }
    }
    void execute(Time now) {
        const auto ped=player();
        if (!ped.valid()) return;
        if (model.active() && (tab==Missions || tab==Money)) return say("Restore your original character first.",gold);
        if (tab!=Money && tab!=Missions && !((tab==PlayerOptions || tab==VehicleOptions) && row<2)) {
            extra(ped,now);
            return;
        }
        if (tab==PlayerOptions || tab==VehicleOptions) {
            if (tab==PlayerOptions && row==0) {
                int max=ENTITY::GET_ENTITY_MAX_HEALTH(ped,FALSE);
                if (max<=0) return say("Health is unavailable.",gold);
                if (ENTITY::GET_ENTITY_HEALTH(ped)>=max) return say("Health is already full.",green);
                ENTITY::SET_ENTITY_HEALTH(ped,max,Entity{},FALSE,FALSE);
                say("Restore health requested.",green);
            } else if (tab==PlayerOptions) {
                PLAYER::CLEAR_PLAYER_WANTED_LEVEL(ped);
                say("Clear wanted level requested.",green);
            } else {
                auto vehicle=PED::GET_VEHICLE_PED_IS_USING(ped,FALSE);
                if (!vehicle.valid() || !ENTITY::DOES_ENTITY_EXIST(vehicle)) return say("Get into a vehicle first.",gold);
                if (row==0) {
                    VEHICLE::SET_VEHICLE_FIXED(vehicle);
                    say("Vehicle repair requested.",green);
                } else {
                    VEHICLE::SET_VEHICLE_DIRT_LEVEL(vehicle,0.f);
                    say("Vehicle wash requested.",green);
                }
            }
            return;
        }
        const auto chosen=selected();
        refresh(now);
        if (tab==Money && balance<0) return say("Account unavailable. Try your wallet.",gold);
        if (tab==Missions && (!chosen || chosen!=selected())) return say(flowNote,gold);
        const int payment=amounts[amount];
        if (!armed || now>=validUntil || confirmedPed!=ped || confirmedNode!=chosen ||
            confirmedAccount!=account || confirmedAmount!=payment) {
            say(tab==Money ? "Add "+cash(payment)+" to "+accounts[account]+"? Press Enter again."
                      : "Skip this mission? Press Enter again to confirm.",gold);
            confirmedNode=chosen; confirmedAccount=account; confirmedAmount=payment;
            confirmedPed=ped; validUntil=now+5000; armed=true;
            return;
        }
        armed=false;
        if (tab==Money) {
            const int which=destinations[account];
            const bool accepted=moneyAdd(which,payment)!=FALSE;
            balance=moneyGet(which);
            if (accepted) say("Deposit accepted. Check your balance.",green);
            else say("Deposit declined. Check the account and its limit.",gold);
        } else {
            char command[40]{}, result[512]{};
            std::snprintf(command,sizeof(command),"pass 0x%08X",chosen);
            if (flowRun(command,result,sizeof(result))==1) {
                say("Skip requested. Wait for the story to update.",green);
                offered.clear(); mission=0; refreshed=now+2500;
                flowNote="Updating story progress…";
            } else say("Skip declined. Return to free roam and try again.",gold);
        }
    }
    int count() const {
        switch(tab) {
            case Home: return length(pages)+1;
            case PlayerOptions: case Garage: return 6;
            case VehicleOptions: case Models: case Arsenal: return 4;
            case World: return 10;
            case Locations: return 5;
            case Clothes: return 7;
            case Money: return 3;
            case Preferences: return 5;
            default: return 2;
        }
    }
    void open(int page,Time now) {
        say(); tab=page; row=0; refresh(now);
        if(tab==World && supported()) {
            sky.hour=std::clamp(CLOCK::GET_CLOCK_HOURS(),0,23);
            sky.minute=std::clamp(CLOCK::GET_CLOCK_MINUTES(),0,59);
        }
        if(tab==Clothes && wardrobe.user.valid() && wardrobe.user!=PLAYER::PLAYER_PED_ID()) wardrobe.reset();
    }
    void upLevel(Time now) {
        const auto old=tab;
        open(Home,now);
        for(int i=0;i<length(pages);i++) if(pages[i]==old) row=i;
    }
    void input(unsigned keys, Time now) {
        if (armed && now>=validUntil) say("Confirmation expired.",muted);
        if (now>=refreshed) refresh(now);
        if (!keys || travel.phase!=Travel::Idle) return;
        if (keys&(Next|Prev)) {
            int i=0;
            for(;i<length(pages) && pages[i]!=tab;i++) {}
            open(pages[cycle(tab==Home ? (keys&Next?-1:0) : i,(keys&Next)?1:-1,length(pages))],now);
            return;
        }
        if (keys&(Up|Down)) {
            say(); row=cycle(row,(keys&Down)?1:-1,count()); return;
        }
        if (tab==Home) {
            if ((keys&(Accept|Right)) && row<length(pages)) open(pages[row],now);
            return;
        }
        int delta=(keys&Left)?-1:1;
        if(keys&(Left|Right|Accept)) {
            if(keys&(Left|Right)) say();
            if(adjust(delta,now)) { say(); return; }
        }
        const bool toggleRow=(tab==PlayerOptions && row>=2 && row<=4) ||
            (tab==World && row==5) || (tab==Arsenal && row==3);
        if ((keys&Accept) || (toggleRow && (keys&(Left|Right)))) execute(now);
    }
};
Menu menu;

struct Panel {
    static constexpr float uy=1.f/1080.f;
    float ux=1.f/1920.f;
    float x(float p) const { return (menu.dockRight?1.f-.025f-420.f*ux:.025f)+ux*p; }
    float y(float p) const { return .05f+uy*p; }
    float rowHeight() const { return menu.condensed?33.f:40.f; }
    float end() const { return 167.f+rowHeight()*menu.count(); }
    float height() const { return end()+34.f+(menu.hints || !menu.message.empty() || menu.tab==Missions?55.f:0.f); }
    uint32_t accent() const { return accents[menu.theme]; }
    void box(float a,float b,float w,float h,uint32_t c,uint32_t d=0) const {
        drawGradient(x(a),y(b),ux*w,uy*h,c,d?d:c,0,0,0);
    }
    void line(float a,float b,float u,float v,uint32_t c,float stroke=1.9f) const {
        drawLine(x(a),y(b),x(u),y(v),stroke*uy,c);
    }
    void text(float a,float b,float size,string s,uint32_t color,bool heavy=false,int align=0,float room=390) const {
        const auto face=heavy?bold:regular;
        const auto width=room*ux;
        while (size>13.f && getTextWidthFont(s.c_str(),size*uy,face)>width) size-=1.f;
        if (getTextWidthFont(s.c_str(),size*uy,face)>width) {
            while (!s.empty() && getTextWidthFont((s+"…").c_str(),size*uy,face)>width) {
                auto n=s.size()-1;
                while(n && (static_cast<unsigned char>(s[n])&0xc0)==0x80) --n;
                s.resize(n);
            }
            s+="…";
        }
        drawTextFont(s.c_str(),x(a),y(b),size*uy,color,align,face);
    }
    void arrow(float a,float b,float dir,uint32_t color) const {
        line(a-dir*3,b-5,a+dir*2,b+.5f,color,2.25f);
        line(a+dir*2,b-.5f,a-dir*3,b+5,color,2.25f);
    }
    void icon(int i,float mid,uint32_t col) const {
        struct Point { float first, second; };
        auto path=[&](std::initializer_list<Point> points) {
            auto last=*points.begin();
            for(auto it=points.begin()+1;it!=points.end();++it) {
                line(27+last.first,mid+last.second,27+it->first,mid+it->second,col,1.7f);
                last=*it;
            }
        };
        auto ring=[&](float a,float b,float size) {
            drawGradient(x(27+a-size/2),y(mid+b-size/2),ux*size,uy*size,col,col,0,uy*size/2,uy*1.6f);
        };
        switch(i) {
            case 0:
                ring(0,-5,8); path({{-8,9},{-8,6},{-6,3},{-3,2},{3,2},{6,3},{8,6},{8,9}}); break;
            case 1:
                path({{-10,-7},{10,-7},{10,7},{-10,7},{-10,-7}}); ring(0,0,7);
                path({{-10,-2},{-6,-6}}); path({{10,2},{6,6}}); break;
            case 2:
                path({{-7,10},{-7,-9},{1,-9},{3,-6},{9,-6},{9,3},{2,3},{0,0},{-7,0}}); break;
            case 3: case 4:
                path({{-9,8},{-9,0},{-5,-7},{5,-7},{9,0},{9,8}}); path({{-9,5},{9,5}});
                path({{-9,-1},{9,-1}}); path({{-7,2},{-4,2}}); path({{4,2},{7,2}});
                if(i==4) path({{2,-10},{5,-13},{8,-10}});
                break;
            case 5:
                ring(0,0,15); ring(0,0,4);
                path({{-11,0},{-6,0}}); path({{11,0},{6,0}});
                path({{0,-11},{0,-6}}); path({{0,11},{0,6}}); break;
            case 6:
                ring(0,-3,13); ring(0,-3,4);
                path({{-6,0},{0,10},{6,0}}); break;
            case 7:
                ring(0,0,10); path({{0,-10},{0,-7}}); path({{0,7},{0,10}});
                path({{-10,0},{-7,0}}); path({{7,0},{10,0}});
                path({{-7,-7},{-5,-5}}); path({{5,-5},{7,-7}});
                path({{-5,5},{-7,7}}); path({{5,5},{7,7}}); break;
            case 8:
                path({{-3,-8},{-6,-8},{-11,-4},{-8,0},{-6,-1},{-6,8},{6,8},{6,-1},{8,0},{11,-4},{6,-8},{3,-8},{0,-5},{-3,-8}});break;
            case 9:
                ring(-4,-4,7); ring(5,-3,6); path({{-10,8},{-10,4},{-7,2},{-2,2},{2,5},{2,8}});
                path({{5,2},{9,4},{9,8}});break;
            case 10:
                for(int j=-1;j<=1;j++) {
                    float t=j*7.f, a=(j==0?4.f:-4.f);
                    path({{-10,t},{a-2,t}}); ring(a,t,5); path({{a+2,t},{10,t}});
                }
                break;
            case 11:
                path({{0,-8},{-8,-8},{-8,8},{0,8}}); path({{-3,0},{10,0}}); path({{4,-6},{10,0},{4,6}}); break;
        }
    }
    void item(int i,const string& name,string value="",bool picker=false,bool enabled=true) const {
        const float rh=rowHeight(), top=167.f+i*rh, mid=top+rh*.5f;
        const bool selected=i==menu.row;
        const auto color=selected ? (enabled?0x13131AFF:0x60596AFF) : (enabled?ink:0x92929FFF);
        if (selected) {
            box(0,top,420,rh,0xF3FBFFFF,0xDCEEF8FF);
            box(0,top,5,rh,accent());
        }
        const bool root=menu.tab==Home;
        if (root) icon(i,mid,color);
        const float size=menu.condensed?16.f:18.f;
        text(root?51.f:17.f,mid-size*.625f,size,name,color,selected,0,root?300.f:172.f);
        if (root) {
            if (i<length(pages)) arrow(398,mid,1,color);
            if (i==0 && (menu.effects.god || menu.effects.endurance || menu.effects.lowProfile)) text(371,mid-9,14,"ACTIVE",selected?color:accent(),true,2);
            if (i==5 && menu.effects.ammo) text(371,mid-9,14,"INFINITE",selected?color:accent(),true,2);
            if (i==9 && menu.model.active()) text(371,mid-9,14,"TEMP",selected?color:accent(),true,2);
        } else if ((value=="On" || value=="Off") && !picker) {
            bool on=value=="On";
            drawGradient(x(361),y(mid-10),ux*41,uy*20,on?0x00827FFF:0x515863FF,on?0x00827FFF:0x515863FF,0,10*uy,0);
            drawGradient(x(on?384.f:364.f),y(mid-7),ux*14,uy*14,ink,ink,0,7*uy,0);
        } else if (!value.empty()) {
            bool arrows=picker && enabled;
            float valueWidth=arrows?177.f:204.f;
            float sizeV=size-1;
            if(arrows) {
                while(sizeV>13 && getTextWidthFont(value.c_str(),sizeV*uy,bold)>valueWidth*ux) sizeV-=1;
                auto tw=std::min(valueWidth,getTextWidthFont(value.c_str(),sizeV*uy,bold)/ux);
                arrow(397,mid,1,color);
                arrow(367-tw,mid,-1,color);
            }
            text(arrows?382.f:403.f,mid-sizeV*.625f,sizeV,value,selected?color:(enabled?accent():color),true,2,valueWidth);
        }
    }
    string rows() const {
        switch(menu.tab) {
            case Home: {
                constexpr const char* options[]={"Player","Money","Missions","Vehicle Spawner","Vehicle Workshop","Weapons","Teleport","Weather & Time","Wardrobe","Character Models","Trainer Settings","Close Trainer"};
                constexpr const char* help[]={"Health, god mode, stamina and police options.",
                    "Add funds to your wallet, stash or bank account.",
                    "Skip available story missions in free roam.",
                    "Pick a class and model, then spawn a vehicle.",
                    "Repair, wash or repaint your vehicle.",
                    "Browse weapons or enable infinite ammo.",
                    "Travel to a waypoint or a saved position.",
                    "Set the clock, change weather or try a scene.",
                    "Wear a complete outfit or save your current look.",
                    "Try a temporary model. Save your progress first.",
                    "Move the menu and customize its appearance.",
                    "Return to the game. Press F4 to reopen."};
                static_assert(length(options)==length(pages)+1 && length(options)==length(help));
                for(int i=0;i<length(options);i++) item(i,options[i]);
                return help[menu.row];
            }
            case Garage: {
                const auto& list=menu.cars();
                string title=pretty(list.title);
                if(title.starts_with("Cars ")) title.erase(0,5);
                item(0,"Class",title,true); item(1,"Model",pretty(list.models[menu.car].name),true);
                item(2,"Distance",std::to_string(6+4*menu.spawnDistance)+" m",true);
                item(3,"Enter on Spawn",enabled(menu.seat));
                item(4,"Spawn Vehicle","Spawn");
                item(5,"Release Vehicle","Release",false,menu.recent.valid());
                if(menu.row==5) return "Let the game manage the last spawned vehicle.";
                if(menu.row==4) return "Choose an open area with space straight ahead.";
                return std::to_string(menu.car+1)+" / "+std::to_string(list.count)+" vehicles in "+title;
            }
            case Arsenal: {
                const auto& list=menu.guns();
                item(0,"Class",list.title,true);
                item(1,"Weapon",list.weapons[menu.gun].name,true);
                item(2,"Give Weapon","Add"); item(3,"Infinite Ammo",enabled(menu.effects.ammo));
                if(menu.row==3) return "Use an infinite clip on supported weapons.";
                return std::to_string(menu.gun+1)+" / "+std::to_string(list.count)+"    "+list.weapons[menu.gun].name;
            }
            case Locations: {
                const auto& t=menu.travel;
                item(0,"Go to Waypoint","Travel");
                item(1,"Save Slot",slotNames[t.slot],true);
                item(2,"Save Position","Save");
                item(3,"Load Position",t.stored[t.slot]?"Travel":"Empty",false,t.stored[t.slot]);
                item(4,"Return Trip",t.hasLast?"Travel":"Empty",false,t.hasLast);
                if(menu.row==4) return "Return to your previous departure point.";
                if(menu.row==0) return "Set a map marker first. Travel on foot.";
                return string("Slot ")+slotNames[t.slot]+(t.stored[t.slot]?"    Saved for this session.":"    No saved location.");
            }
            case World: {
                const auto& s=menu.sky;
                item(0,"Weather",weatherNames[s.weather],true);
                item(1,"Apply Weather","Apply");
                item(2,"Hour",two(s.hour),true); item(3,"Minute",two(s.minute),true);
                item(4,"Set Time",two(s.hour)+":"+two(s.minute));
                item(5,"Freeze Clock",enabled(s.frozen));
                item(6,"Scene",scenes[s.scene].name,true);
                item(7,"Apply Scene","Apply");
                item(8,"Natural Weather","Reset");
                item(9,"Lightning Flash","Trigger");
                if(menu.row==6 || menu.row==7) {
                    auto pick=scenes[s.scene];
                    return two(pick.hour)+":"+two(pick.minute)+"    /    "+weatherNames[pick.sky];
                }
                if(menu.row==8) return "Release the weather override and unfreeze time.";
                return "Story events may override world settings.";
            }
            case Clothes: {
                const auto& look=menu.wardrobe;
                item(0,"Collection",look.fit?"Men":"Women",true);
                item(1,"Outfit",styles[look.style].label,true);
                item(2,"Wear Outfit","Apply");
                item(3,"Look Slot",slotNames[look.slot],true);
                item(4,"Save Current Look","Save");
                item(5,"Wear Saved Look",look.slots[look.slot]?"Apply":"Empty",false,look.slots[look.slot]!=0);
                item(6,"Original Outfit","Restore",false,look.original!=0);
                if(menu.row>=3 && menu.row<6) return "Three looks per character for this session.";
                return "The first outfit is kept for quick restoration.";
            }
            case Models: {
                const auto& m=menu.model;
                item(0,"Collection",m.fit?"Men":"Women",true);
                item(1,"Model",styles[m.choice].label,true);
                item(2,"Change Model",menu.armed?"Confirm":"Switch",false,!m.active());
                item(3,"Original Character","Restore",false,m.active());
                return m.active()?"Restore your character before saving.":"On foot in free roam. Make a manual save first.";
            }
            case Money:
                item(0,"Account",accounts[menu.account],true);
                item(1,"Amount",cash(amounts[menu.amount]),true);
                item(2,"Add Money",menu.armed?"Confirm":("+"+cash(amounts[menu.amount])),false,menu.balance>=0);
                return string(accounts[menu.account])+" balance   "+cash(menu.balance);
            case Missions: {
                auto m=menu.selected()?menu.offered[menu.mission]:nullptr;
                item(0,"Mission",m?m->title:"None",menu.offered.size()>1,m!=nullptr);
                item(1,"Skip Mission",menu.armed?"Confirm":(m?"Skip":"Unavailable"),false,m!=nullptr);
                if(!m) return menu.flowNote;
                if(menu.row==0) return "Chapter "+std::to_string(m->chapter)+"    /    "+std::to_string(menu.mission+1)+" of "+std::to_string(menu.offered.size())+" available";
                return "Save first. A skip can change story progress.";
            }
            case PlayerOptions:
                item(0,"Restore Health","Heal"); item(1,"Clear Wanted Level","Clear");
                item(2,"God Mode",enabled(menu.effects.god));
                item(3,"Infinite Stamina",enabled(menu.effects.endurance));
                item(4,"Police Ignore",enabled(menu.effects.lowProfile));
                item(5,"Reset Effects","Reset");
                if(menu.row==5) return "Turn off all player effects, including ammo.";
                return "Effects follow the current player until switched off.";
            case VehicleOptions:
                item(0,"Repair Vehicle","Repair"); item(1,"Wash Vehicle","Wash");
                item(2,"Body Color",finishes[menu.paint],true); item(3,"Apply Paint","Paint");
                return menu.row<2?"Use this while seated in a vehicle.":"Applies the nearest available body color.";
            default:
                item(0,"Position",menu.dockRight?"Right":"Left",true);
                item(1,"Accent Color",themes[menu.theme],true);
                item(2,"Row Spacing",menu.condensed?"Compact":"Normal",true);
                item(3,"Show Hints",menu.hints?"On":"Off");
                item(4,"Free Roam Autosave",menu.autosave?std::to_string(Menu::intervals[menu.autosave])+" min":"Off",true);
                if(menu.row==4) return "Uses the game's autosave slot outside missions and combat.";
                return "These preferences apply to this session.";
        }
    }
    void paint() const {
        if (header>=0) drawImage(header,x(0),y(0),420*ux,130*uy,1.f);
        else {
            box(0,0,420,130,0x4B2B79FF,0xE76651FF);
            text(210,26,40,"Cognac",ink,true,1); text(210,79,17,"T R A I N E R",ink,true,1);
        }
        box(0,130,420,37,0x07101AFF);
        box(0,130,420,2,accent());
        text(16,139,16,headings[menu.tab],accent(),true);
        if(menu.tab!=Home) text(250,141,13,"STORY MODE",muted,false,1);
        text(403,139,16,std::to_string(menu.row+1)+" / "+std::to_string(menu.count()),ink,true,2);
        box(0,167,420,end()-167,0x091421F1);
        auto help=rows();
        if (!menu.message.empty()) help=menu.message;
        const auto foot=end();
        box(0,foot,420,34,0x07101AFF);
        box(0,foot,420,2,accent());
        text(15,foot+9,13,menu.tab==Home?"Enter   Select":"Enter   Apply",ink,true);
        text(210,foot+9,13,menu.armed?"Esc   Cancel":(menu.tab==Home?"↑ ↓   Move":"Esc   Back"),ink,true,1);
        text(404,foot+9,13,"F4   Close",ink,true,2);
        if(height()>foot+34) {
            box(0,foot+39,420,50,0x0D1C2AF5);
            box(0,foot+39,3,50,menu.armed?gold:accent());
            text(15,foot+54,15,help,menu.message.empty()?muted:menu.color,false,0,388);
        }
    }
};

void close() {
    if (owner) inputOwnerPop(owner);
    owner=0; menu.say(); pressed=0;
}
void tick(Time now) {
    menu.advance(now);
    menu.maybeSave(now);
    const unsigned keys=pressed;
    pressed=0;
    if (!owner && !(keys&Toggle)) return;
    if ((settings && WaitForSingleObject(settings,0)==WAIT_OBJECT_0) || (keys&Hide)) {
        close(); return;
    }
    if (keys&Toggle) {
        if (owner) { close(); return; }
        owner=inputOwnerPush(self,"Cognac Trainer",block);
        if (!owner) return;
        menu.open(Home,now);
    }
    if (!owner || !inputOwnerIsTop(owner)) { menu.say(); return; }
    if (keys&Back) {
        if(menu.travel.phase!=Travel::Idle) {menu.travel.rollback(now); menu.say("Returning to your starting point.");}
        else if (menu.armed) menu.say("Cancelled.");
        else if(menu.tab!=Home) menu.upLevel(now);
        else { close(); return; }
    } else if (menu.tab==Home && menu.row==length(pages) && (keys&Accept)) {
        close(); return;
    } else if (!(keys&Toggle)) menu.input(keys,now);
    Panel panel;
    RECT rect{};
    if (GetClientRect(GetForegroundWindow(),&rect) && rect.right>0 && rect.bottom>0)
        panel.ux=std::min(.92f/420.f,Panel::uy*rect.bottom/rect.right);
    panel.paint();
}

#ifndef STORY_TEST
void run() {
    unloadHandlerRegister(self,[](){ menu.reset(); close(); });
    eventSubscribe(self,"save_done",[](const char*,const char*,void*){menu.deferSave(GetTickCount64());},nullptr);
    wchar_t name[80]{};
    swprintf_s(name,L"Local\\Cognac.Settings.%lu",GetCurrentProcessId());
    settings=CreateEventW(nullptr,TRUE,FALSE,name);
    header=createTexture("Story/Banner.png");
    if (header>=0) preloadTextures(&header,1);
    const int trigger=VK_F4;
    inputClaim(self,"Cognac Trainer",&trigger,1,"Open trainer");
    regular=std::max(0,createFont("Story/Inter-Regular.ttf",400,FALSE));
    bold=std::max(0,createFont("Story/Inter-SemiBold.ttf",600,FALSE));
    for (;;) { tick(GetTickCount64()); scriptWait(0); }
}
#endif
}
#ifndef STORY_TEST
BOOL APIENTRY DllMain(HMODULE module, DWORD reason, LPVOID) {
    if (reason==DLL_PROCESS_ATTACH) {
        story::self=module;
        scriptRegister(module,story::run);
        keyboardHandlerRegister(story::keyboard);
    } else if (reason==DLL_PROCESS_DETACH) {
        keyboardHandlerUnregister(story::keyboard);
        scriptUnregister(module);
        if (story::settings) CloseHandle(story::settings);
    }
    return TRUE;
}
#endif
