// Deterministic story-mode fixture. No game DLL or game data is loaded by these tests.
#pragma once
#include "types.h"
struct VhFlow { BOOL running, ticking, busy; int activeNodes; };
constexpr int VH_BLOCK_KEYBOARD=1, VH_BLOCK_PAD_NAV=2, VH_BLOCK_MOUSE=4;
constexpr int VH_MONEY_WALLET=0, VH_MONEY_STASH=1, VH_MONEY_CHECKING=2;
namespace fixture {
    inline int autosaves=0;
    inline unsigned long long clock=0, flowCost=0;
    inline int flowSearches=0;
    inline std::string logged;
    inline bool fighting=false;
    inline int saving=0, deposits=0, skips=0, health=50, repairs=0, washes=0, clears=0, to=-1, lastAmount=0;
    inline bool known=true, top=true, accept=true, loaded=true;
    inline Entity player{7,0};
    inline VhFlow flow{TRUE,TRUE,FALSE,1};
    inline uint32_t node=0x2BDCBCCF;
    inline std::string command;
}
inline bool gameStoryKnown() { return fixture::known; }
inline uint32_t getGameVersion() { return 1794606036u; }
inline BOOL getFlowState(VhFlow* flow) { fixture::clock+=fixture::flowCost; ++fixture::flowSearches; *flow=fixture::flow; return fixture::loaded; }
inline void logLine(const char* line) { fixture::logged=line; }
inline int getFlowActiveNodes(uint32_t* nodes,int) { nodes[0]=fixture::node; return 1; }
inline int autosaveRunning() { return fixture::saving; }
inline int64_t moneyGet(int) { return 8650; }
inline BOOL moneyAdd(int which,int64_t amount) {
    fixture::to=which; fixture::lastAmount=static_cast<int>(amount); ++fixture::deposits;
    return fixture::accept;
}
inline int flowRun(const char* line,char*,int) { ++fixture::skips; fixture::command=line; return fixture::accept; }
namespace CAM { inline BOOL IS_SCREEN_FADED_OUT() {return FALSE;} }
namespace ENTITY {
inline BOOL DOES_ENTITY_EXIST(Entity player){ return player.valid(); }
inline int GET_ENTITY_MAX_HEALTH(Entity,BOOL){ return 200; }
inline int GET_ENTITY_HEALTH(Entity){ return fixture::health; }
inline void SET_ENTITY_HEALTH(Entity,int max,Entity,BOOL,BOOL){fixture::health=max;}
}
namespace PLAYER {
inline int GET_PLAYER_WANTED_LEVEL(Entity){return 0;}
inline Entity PLAYER_PED_ID(){return fixture::player;}
inline int GET_PLAYER_INDEX(){return 0;}
inline BOOL IS_PLAYER_PLAYING(int){return TRUE;}
inline void CLEAR_PLAYER_WANTED_LEVEL(Entity){++fixture::clears;}
}
namespace PED {
inline BOOL IS_PED_SHOOTING(Entity){return FALSE;}
inline BOOL IS_PED_RELOADING(Entity){return FALSE;}
inline BOOL IS_PED_IN_COMBAT(Entity,Entity){return fixture::fighting;}
inline BOOL IS_PED_DEAD_OR_DYING(Entity,BOOL){return FALSE;}
inline Entity GET_VEHICLE_PED_IS_USING(Entity,BOOL){return {18,0};}
}
namespace VEHICLE {inline void SET_VEHICLE_DIRT_LEVEL(Entity,float){++fixture::washes;}inline void SET_VEHICLE_FIXED(Entity){++fixture::repairs;} }
inline int inputOwnerPush(HMODULE,const char*,uint32_t){return 8;}
inline BOOL inputOwnerPop(int){return TRUE;}
inline BOOL inputOwnerIsTop(int){return fixture::top;}
void drawGradient(float,float,float,float,uint32_t,uint32_t,int,float,float);
float getTextWidthFont(const char*,float,int);
void drawTextFont(const char*,float,float,float,uint32_t,int,int);
void drawLine(float,float,float,float,float,uint32_t);
void drawImage(int,float,float,float,float,float);

namespace fixture {
    inline bool damaged=true,visible=true,invincible=false,ammo=false,quiet=false,stamina=false;
    inline bool marker=true,collision=true,wet=false,onHold=false,clockStopped=false,vehiclePresent=false;
    inline bool grant=true,ready=true;
    inline int spawnCount=0,wearCount=0,released=0,actors=0,teleports=0,weaponCount=0;
    inline int hour=8,minute=15,lightning=0;
    inline uint32_t weather=0,pending=0,weapon=0,paint=0,lastLook=0;
    inline Vector3 pos{12,33,80},target{250,410,5};
}
inline uint32_t holdGameSaves(DWORD ms) {fixture::onHold=ms!=0;return fixture::pending;}
inline void scriptWait(DWORD){}
inline BOOL spawnVehicle(uint64_t key,Vector3,float,Vehicle* out) {
    if(!fixture::grant || !key) return FALSE;
    *out={static_cast<uint64_t>(100+ ++fixture::spawnCount),0};return TRUE;
}
inline BOOL spawnPed(uint64_t key,Vector3,float,Ped* out) {
    if(!fixture::grant || !key) return FALSE;
    *out={static_cast<uint64_t>(300+ ++fixture::actors),0};return TRUE;
}
inline BOOL giveWeapon(Ped,uint32_t item) {
    if(!fixture::grant)return FALSE;
    ++fixture::weaponCount;fixture::weapon=item;return TRUE;
}
inline BOOL vehiclePaintNearest(Vehicle,int,uint32_t c,uint32_t*,uint32_t*,float*){fixture::paint=c;return TRUE;}
inline uint32_t outfitSave(Ped){static uint32_t seq=31;return fixture::grant?++seq:0;}
inline void outfitRelease(uint32_t){++fixture::released;}
inline BOOL outfitApply(Ped,uint32_t id){++fixture::wearCount;fixture::lastLook=id;return fixture::grant;}
namespace ENTITY {
inline Vector3 GET_ENTITY_COORDS(Entity,BOOL){return fixture::pos;}
inline Vector3 GET_OFFSET_FROM_ENTITY_IN_WORLD_COORDS(Entity,Vector3 shift){return {12,33+shift.y,80+shift.z};}
inline float GET_ENTITY_HEADING(Entity){return 20.f;}
inline void SET_ENTITY_HEADING(Entity,float){}
inline BOOL GET_ENTITY_CAN_BE_DAMAGED(Entity){return fixture::damaged;}
inline BOOL IS_ENTITY_VISIBLE(Entity){return fixture::visible;}
inline BOOL IS_ENTITY_IN_AIR(Entity){return FALSE;}
inline BOOL IS_ENTITY_IN_WATER(Entity){return FALSE;}
inline void SET_ENTITY_VISIBLE(Entity,BOOL yes){fixture::visible=yes!=0;}
inline void SET_ENTITY_INVINCIBLE(Entity,BOOL yes){fixture::invincible=yes!=0;}
inline void SET_ENTITY_CAN_BE_DAMAGED(Entity,BOOL yes){fixture::damaged=yes!=0;}
inline void FREEZE_ENTITY_POSITION(Entity,BOOL yes){fixture::onHold=yes!=0;}
inline void SET_ENTITY_VELOCITY(Entity,Vector3){}
inline void SET_ENTITY_COORDS_NO_OFFSET(Entity,Vector3 p,BOOL,BOOL,BOOL,float){fixture::pos=p; ++fixture::teleports;}
inline void SET_ENTITY_COLLISION(Entity,BOOL,BOOL,BOOL){}
inline BOOL HAS_COLLISION_LOADED_AROUND_ENTITY(Entity){return fixture::collision;}
inline void SET_VEHICLE_AS_NO_LONGER_NEEDED(Any){}
inline void DELETE_ENTITY(Any){}
}
namespace _UNNAMED {inline BOOL _0x0AB768C90340657C(int,Entity p,BOOL,BOOL,BOOL){fixture::player=p;return TRUE;}}
namespace MISC {
inline int _GET_STATUS_OF_SAVEGAME_OPERATION(int){return 0;}
inline BOOL GET_GROUND_Z_AND_NORMAL_FOR_3D_COORD(Vector3,Any ground,Any){*reinterpret_cast<float*>(ground)=10.f;return fixture::ready;}
inline void SET_WEATHER_TYPE(Hash k,BOOL,BOOL,BOOL,float,BOOL,BOOL){fixture::weather=k;}
inline void CLEAR_WEATHER_TYPE_PERSIST(){fixture::weather=0;}
inline void FORCE_LIGHTNING_FLASH(){++fixture::lightning;}
}
namespace _UNNAMED {inline BOOL _0xC558FB942845F764(){++fixture::autosaves;return TRUE;}}
namespace STREAMING {inline void REQUEST_COLLISION_AT_COORD(Vector3){}}
namespace WATER {inline BOOL GET_WATER_HEIGHT_NO_WAVES(Vector3,Any z){*reinterpret_cast<float*>(z)=16.f;return fixture::wet;}}
namespace HUD {inline BOOL IS_WAYPOINT_ACTIVE(){return fixture::marker;}}
namespace MAP {inline Vector3 _GET_WAYPOINT_COORDS(){return fixture::target;}}
namespace WEAPON {inline void SET_PED_INFINITE_AMMO_CLIP(Ped,BOOL value){fixture::ammo=value!=0;}}
namespace PLAYER {inline void SET_POLICE_IGNORE_PLAYER(Ped,BOOL value){fixture::quiet=value!=0;}}
namespace PED {
inline void _RESTORE_PED_STAMINA(Ped,float){fixture::stamina=true;}
inline BOOL IS_PED_IN_ANY_VEHICLE(Ped,BOOL,BOOL,BOOL){return fixture::vehiclePresent;}
inline void SET_PED_INTO_VEHICLE(Ped,Vehicle,int){fixture::vehiclePresent=true;}
}
namespace VEHICLE {inline Entity GET_PED_IN_VEHICLE_SEAT(Entity,int){return {};}}
namespace CLOCK {
inline int GET_CLOCK_HOURS(){return fixture::hour;}
inline int GET_CLOCK_MINUTES(){return fixture::minute;}
inline void SET_CLOCK_TIME(int h,int m,int,BOOL){fixture::hour=h;fixture::minute=m;}
inline void PAUSE_CLOCK(BOOL paused,BOOL){fixture::clockStopped=paused!=0;}
}
