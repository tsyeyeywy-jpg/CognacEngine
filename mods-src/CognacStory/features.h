// Runtime actions. All SDK calls run on the registered story script fiber.
#pragma once
namespace story {
constexpr int carGroups[]={25,27,19,21,22,28,13,14,15,16,17,18,20,23,24,26,36,38,37,0,32,42,44,1,12,30,31,34,39,43};
struct Style { const char* label; const char* pattern; bool work; };
constexpr Style styles[]={
    {"City Casual","a_%c_x_aa_daywear_casual_mixed_mid_00",false},
    {"Business","a_%c_m_aa_corporate_formal_mixed_high_00",false},
    {"Training","a_%c_x_aa_activewear_casual_mixed_mid_00",false},
    {"Coast Guard","s_%c_x_aa_coastguard_00",true},
    {"Ranger","s_%c_x_aa_parkranger_00",true},
    {"Medic","s_%c_x_aa_medicalstaff_00",true},
    {"Barista","s_%c_x_aa_baristafranchise_00",true},
    {"Hotel Staff","s_%c_x_aa_hotelstaffcasual_00",true},
    {"Office","s_%c_x_aa_officeworkercasual_00",true},
    {"Security","s_%c_x_aa_securityguard_00",true}
};
constexpr const char* weatherNames[]={"Sunny","Clear","Light Clouds","Overcast","Fog","Drizzle","Heavy Rain","Thunderstorm","Tropical Storm","Hurricane"};
constexpr const char* weatherIds[]={"sunny","am_clear","clouds","overcast","fog","drizzle","am_heavyrain","am_thunder_storm","am_tropical_storm","hurricane"};
struct Scene { const char* name; int hour, minute, sky; };
constexpr Scene scenes[]={{"Golden Hour",18,30,0},{"Midnight Run",0,10,6},{"Foggy Morning",6,15,4},{"Tropical Dusk",19,40,7},{"Beach Day",12,30,1}};
constexpr const char* finishes[]={"Coral","Glacier","Lagoon","Midnight","Citrus","Pearl","Violet"};
constexpr uint32_t paints[]={0xff5347,0x73c7ff,0x0fcabb,0x111525,0xffbf21,0xf8f5e9,0x9955ef};
constexpr const char* slotNames[]={"A","B","C"};
template<class T,size_t N> constexpr int length(const T(&)[N]) { return static_cast<int>(N); }
uint32_t weatherKey(const char* name) {
    uint32_t key=0;
    while (*name) { key+=static_cast<unsigned char>(*name++); key+=key<<10; key^=key>>6; }
    key+=key<<3; key^=key>>11; return key+(key<<15);
}
bool exists(Entity p) { return p.valid() && ENTITY::DOES_ENTITY_EXIST(p); }
bool roaming() {
    VhFlow f{};
    return getFlowState(&f) && f.running && f.ticking && !f.busy;
}
bool saving() {
    return autosaveRunning()!=0 || MISC::_GET_STATUS_OF_SAVEGAME_OPERATION(0)==1 || MISC::_GET_STATUS_OF_SAVEGAME_OPERATION(1)==1;
}
bool pointOk(Vector3 at) {
    return std::isfinite(at.x) && std::isfinite(at.y) && std::isfinite(at.z) &&
        std::abs(at.x)<50000 && std::abs(at.y)<50000 && std::abs(at.z)<3000;
}
void moveTo(Entity target,Vector3 at) {
    ENTITY::SET_ENTITY_VELOCITY(target,{});
    ENTITY::SET_ENTITY_COORDS_NO_OFFSET(target,at,FALSE,FALSE,FALSE,0.f);
}
string two(int n) { return (n<10?"0":"")+std::to_string(n); }
string enabled(bool yes) { return yes?"On":"Off"; }
string pretty(string s) {
    bool upper=true;
    for(char& c:s) {
        if(c=='_') c=' ';
        if(upper && c>='a' && c<='z') c=static_cast<char>(c-'a'+'A');
        upper=c==' ' || c=='-';
    }
    return s;
}
uint64_t styleKey(int index,int fit) {
    const auto& style=styles[index];
    char name[96]{};
    std::snprintf(name,sizeof(name),style.pattern,fit?'m':'f');
    const auto& group=kPeds.groups[(style.work?2:0)+fit];
    for(int i=0;i<group.count;i++) if(!std::strcmp(group.models[i].name,name)) return group.models[i].key;
    return 0;
}

struct Effects {
    Ped subject{};
    bool god=false, endurance=false, ammo=false, lowProfile=false, couldTakeDamage=true;
    Time next=0;
    void release() {
        if (exists(subject)) {
            if(god) {
                ENTITY::SET_ENTITY_INVINCIBLE(subject,!couldTakeDamage);
                ENTITY::SET_ENTITY_CAN_BE_DAMAGED(subject,couldTakeDamage);
            }
            if(ammo) WEAPON::SET_PED_INFINITE_AMMO_CLIP(subject,FALSE);
            if(lowProfile) PLAYER::SET_POLICE_IGNORE_PLAYER(subject,FALSE);
        }
        *this={};
    }
    void apply(Time now) {
        if(!subject.valid() || now<next) return;
        next=now+400;
        if(PLAYER::PLAYER_PED_ID()!=subject || !exists(subject)) { release(); return; }
        if(god) {
            ENTITY::SET_ENTITY_INVINCIBLE(subject,TRUE);
            ENTITY::SET_ENTITY_CAN_BE_DAMAGED(subject,FALSE);
        }
        if(endurance) PED::_RESTORE_PED_STAMINA(subject,100.f);
        if(ammo) WEAPON::SET_PED_INFINITE_AMMO_CLIP(subject,TRUE);
        if(lowProfile) PLAYER::SET_POLICE_IGNORE_PLAYER(subject,TRUE);
    }
    void toggle(Ped ped,int which) {
        if(ped!=subject) {release(); subject=ped;}
        if(which==0) {
            if(!god) couldTakeDamage=ENTITY::GET_ENTITY_CAN_BE_DAMAGED(ped)!=FALSE;
            god=!god;
            if(!god) {
                ENTITY::SET_ENTITY_INVINCIBLE(ped,!couldTakeDamage);
                ENTITY::SET_ENTITY_CAN_BE_DAMAGED(ped,couldTakeDamage);
            }
        }
        if(which==1) endurance=!endurance;
        if(which==2) {ammo=!ammo; if(!ammo) WEAPON::SET_PED_INFINITE_AMMO_CLIP(ped,FALSE);}
        if(which==3) {lowProfile=!lowProfile; if(!lowProfile) PLAYER::SET_POLICE_IGNORE_PLAYER(ped,FALSE);}
        if(!god && !ammo && !endurance && !lowProfile) subject={};
        next=0; apply(0);
    }
};

struct Travel {
    enum Phase { Idle, Searching, Landing, Returning } phase=Idle;
    Ped subject{};
    Vector3 original{},destination{},last{},pins[3]{};
    bool hasLast=false, stored[3]{};
    int slot=0;
    Time started=0,ready=0;
    void start(Ped p,Vector3 to,Time now,bool waypoint) {
        subject=p; original=ENTITY::GET_ENTITY_COORDS(p,FALSE);
        destination=to; started=now; ready=0;
        phase=waypoint?Searching:Landing;
        ENTITY::FREEZE_ENTITY_POSITION(subject,TRUE);
        if(waypoint) to.z=std::max(150.f,to.z+60.f);
        STREAMING::REQUEST_COLLISION_AT_COORD(to);
        moveTo(subject,to);
    }
    void cancel() {
        if(phase!=Idle && exists(subject)) {
            STREAMING::REQUEST_COLLISION_AT_COORD(original);
            moveTo(subject,original);
            ENTITY::FREEZE_ENTITY_POSITION(subject,FALSE);
        }
        phase=Idle;
    }
    void rollback(Time now) {
        phase=Returning; started=now; ready=0;
        moveTo(subject,original);
    }
    // Keep the player still until collision is present at the actual landing height.
    const char* update(Time now) {
        if(phase==Idle) return nullptr;
        if(!exists(subject) || PLAYER::PLAYER_PED_ID()!=subject) {
            cancel(); return "Travel cancelled. Character changed.";
        }
        auto at=ENTITY::GET_ENTITY_COORDS(subject,FALSE);
        STREAMING::REQUEST_COLLISION_AT_COORD(at);
        bool loaded=ENTITY::HAS_COLLISION_LOADED_AROUND_ENTITY(subject)!=FALSE;
        if(!loaded) ready=0;
        else if(!ready) ready=now;
        bool stable=ready && now-ready>=600;
        if(phase==Returning) {
            if(!stable && now-started<6500) return nullptr;
            ENTITY::FREEZE_ENTITY_POSITION(subject,FALSE); phase=Idle;
            return "Travel cancelled. Returned to your starting point.";
        }
        if(now-started>8500 || autosaveRunning()!=0) { rollback(now); return nullptr; }
        if(!stable) return nullptr;
        if(std::abs(at.x-destination.x)>10 || std::abs(at.y-destination.y)>10) {
            rollback(now); return nullptr;
        }
        if(phase==Searching) {
            // VM output buffers must be 16-byte aligned, even for single floats.
            alignas(16) float ground[4]{},normal[4]{},water[4]{};
            Vector3 probe{destination.x,destination.y,1000.f};
            if(!MISC::GET_GROUND_Z_AND_NORMAL_FOR_3D_COORD(probe,reinterpret_cast<Any>(ground),reinterpret_cast<Any>(normal)) ||
               !std::isfinite(ground[0]) || std::abs(ground[0])>2000 ||
               (WATER::GET_WATER_HEIGHT_NO_WAVES(probe,reinterpret_cast<Any>(water)) && water[0]>ground[0]+.2f)) {
                rollback(now); return nullptr;
            }
            destination.z=ground[0]+1.1f;
            moveTo(subject,destination);
            started=now; ready=0; phase=Landing; return nullptr;
        }
        last=original; hasLast=true;
        ENTITY::FREEZE_ENTITY_POSITION(subject,FALSE);
        phase=Idle; return "Arrived. Return Trip takes you back.";
    }
};

struct Wardrobe {
    Ped user{};
    uint32_t original=0, slots[3]{};
    int slot=0, style=0, fit=0;
    void reset() {
        if(original) outfitRelease(original);
        original=0;
        for(auto& saved:slots) {
            if(saved) outfitRelease(saved);
            saved=0;
        }
        user={};
    }
    bool work(Ped p,int row) {
        if(user!=p) { reset(); user=p; }
        if(row==4) {
            auto saved=outfitSave(p);
            if(!saved) return false;
            if(slots[slot]) outfitRelease(slots[slot]);
            slots[slot]=saved; return true;
        }
        if(row==6) return original && outfitApply(p,original);
        if(!original) original=outfitSave(p);
        if(!original) return false;
        if(row==5) return slots[slot] && outfitApply(p,slots[slot]);
        // Snapshot a complete outfit from a temporary, fully dressed preset actor.
        auto key=styleKey(style,fit);
        alignas(16) Ped source{};
        if(!key || !spawnPed(key,ENTITY::GET_OFFSET_FROM_ENTITY_IN_WORLD_COORDS(p,{0,-3,0}),0,&source) ||
           !exists(source) || source==p) return false;
        ENTITY::SET_ENTITY_VISIBLE(source,FALSE);
        auto look=outfitSave(source);
        ENTITY::DELETE_ENTITY(reinterpret_cast<Any>(&source));
        if(!look) return false;
        bool done=PLAYER::PLAYER_PED_ID()==p && !saving() && outfitApply(p,look);
        outfitRelease(look);
        return done;
    }
};

struct Model {
    Ped home{},created{};
    int choice=0,fit=0;
    bool originalDamage=true, originalVisible=true;
    Time check=0;
    bool active() const { return home.valid(); }
    void park(bool on) {
        if(!exists(home)) return;
        ENTITY::SET_ENTITY_VISIBLE(home,!on && originalVisible);
        ENTITY::SET_ENTITY_COLLISION(home,!on,!on,FALSE);
        ENTITY::FREEZE_ENTITY_POSITION(home,on);
        ENTITY::SET_ENTITY_INVINCIBLE(home,on || !originalDamage);
        ENTITY::SET_ENTITY_CAN_BE_DAMAGED(home,!on && originalDamage);
    }
    static bool select(Ped p,bool wait) {
        _UNNAMED::_0x0AB768C90340657C(PLAYER::GET_PLAYER_INDEX(),p,FALSE,TRUE,FALSE);
        if(wait) for(int i=0;i<12 && PLAYER::PLAYER_PED_ID()!=p;i++) scriptWait(0);
        return PLAYER::PLAYER_PED_ID()==p;
    }
    void clear() {
        park(false);
        if(exists(created) && created!=home && created!=PLAYER::PLAYER_PED_ID()) {
            alignas(16) Ped temporary=created;
            ENTITY::DELETE_ENTITY(reinterpret_cast<Any>(&temporary));
        }
        home={}; created={};
        holdGameSaves(0);
    }
    bool back(bool wait=true) {
        if(!active()) return false;
        if(!exists(home)) {clear();return false;}
        if(PLAYER::PLAYER_PED_ID()==created && exists(created)) {
            moveTo(home,ENTITY::GET_ENTITY_COORDS(created,FALSE));
            ENTITY::SET_ENTITY_HEADING(home,ENTITY::GET_ENTITY_HEADING(created));
            park(false);
            if(!select(home,wait)) {park(true);return false;}
        }
        clear(); return true;
    }
    bool change(Ped p) {
        if(active() || !roaming() || saving() || PED::IS_PED_IN_ANY_VEHICLE(p,FALSE,FALSE,FALSE)) return false;
        auto key=styleKey(choice,fit);
        if(!key) return false;
        if(holdGameSaves(12000)!=0) { holdGameSaves(0); return false; }
        home=p;
        originalDamage=ENTITY::GET_ENTITY_CAN_BE_DAMAGED(p)!=FALSE;
        originalVisible=ENTITY::IS_ENTITY_VISIBLE(p)!=FALSE;
        auto pos=ENTITY::GET_ENTITY_COORDS(p,FALSE);
        auto angle=ENTITY::GET_ENTITY_HEADING(p);
        park(true);
        alignas(16) Ped actor{};
        bool ok=spawnPed(key,pos,angle,&actor)!=FALSE;
        created=actor;
        if(!ok || !exists(actor) || actor==p || PLAYER::PLAYER_PED_ID()!=p || saving() ||
           holdGameSaves(12000)!=0 || !select(actor,true)) {clear(); return false;}
        return true;
    }
};

struct Sky {
    bool applied=false, frozen=false;
    int weather=0, hour=18, minute=0, scene=0;
    void apply() {
        MISC::SET_WEATHER_TYPE(weatherKey(weatherIds[weather]),TRUE,TRUE,TRUE,0.f,TRUE,FALSE);
        applied=true;
    }
    void clock() { CLOCK::SET_CLOCK_TIME(hour,minute,0,FALSE); }
    void preset() {
        const auto& pick=scenes[scene];
        hour=pick.hour; minute=pick.minute; weather=pick.sky;
        clock(); apply();
    }
    void release() {
        if(applied) {MISC::CLEAR_WEATHER_TYPE_PERSIST(); applied=false;}
        if(frozen) {CLOCK::PAUSE_CLOCK(FALSE,FALSE); frozen=false;}
    }
};
}
