// Built into the portable DLL. ScriptHook VI is an optional runtime API.
// All game calls are issued on our registered script fiber.
#define WIN32_LEAN_AND_MEAN
#define NOMINMAX
#include <windows.h>
#include <Xinput.h>
#include <initializer_list>
#include <intrin.h>
#include <cmath>
#include <cstddef>
#include <cstdint>
#include <cstring>
#include <cstdio>

extern "C" int collectors_map_take_waypoint(float*, float*);
extern "C" void collectors_progress_tick(int (*read_found)(uint32_t));
extern "C" void collectors_inventory_progress_tick(int (*read_count)(uint32_t));
extern "C" int collectors_minimap_enabled();
extern "C" void collectors_minimap_wake();
using PresentCallback=void (*)(const void*,void*);
extern "C" void collectors_present(const void*,void*);
namespace {
using U32 = uint32_t;
using I32 = int32_t;
using U64 = uint64_t;
using Ptr = uintptr_t;
using Script = void (*)(void*);
struct Api {
    U32 size;
    uint16_t major;
    uint16_t minor;
    void (*log)(const char*);
    const char* (*game_name)();
    U32 (*build)();
    int (*blocked)();
    int (*register_script)(void*, Script, void*);
    void (*unregister_module)(void*);
    void (*wait)(U32);
    void (*init)(U64);
    void (*push)(U64);
    const U64* (*call)();
    // Slots +0x58 through +0x90 are unrelated. In the 1.12 table +0x90
    // takes two arguments and cannot be used to check native availability.
    void* opaque[6];
    int (*register_present)(PresentCallback,void*);
    void* unregister_present;
    int (*native_exists)(U64);
};
static_assert(offsetof(Api, register_script) == 0x28);
static_assert(offsetof(Api, register_present) == 0x88);
static_assert(offsetof(Api, wait) == 0x38 && offsetof(Api, call) == 0x50);
static_assert(offsetof(Api, native_exists) == 0x98 && sizeof(Api) == 0xA0);
constexpr U32 build = 1794606036;
const Api* api{};
HMODULE plugin{};

template<class T>
void resolve(HMODULE mod, const char* sym, T& out) {
    auto entry = GetProcAddress(mod, sym);
    static_assert(sizeof(entry) == sizeof(out));
    std::memcpy(&out, &entry, sizeof(out));
}

constexpr U64 engine(const char* name) {
    U32 hash = 0;
    for (; *name; ++name) {
        auto c = static_cast<uint8_t>(*name);
        if (c >= 'A' && c <= 'Z') c += 'a' - 'A';
        hash += c;
        hash += hash << 10;
        hash ^= hash >> 6;
    }
    hash += hash << 3;
    hash ^= hash >> 11;
    hash += hash << 15;
    return 0x5649000000000000ULL | hash;
}
static_assert(engine("_SET_NEW_WAYPOINT_AT_COORD") == 0x564900008CC6F951ULL);

// Match the installed profile by both native ID and build. Try only keys
// that the SHVI dispatcher actually reports as bound on this machine.
U64 available(U64 key, U64 id) {
    if (api->native_exists(key) == 1) return key;
    return api->native_exists(id) == 1 ? id : 0;
}
U64 foundNative{};
U64 playerPedNative{}, inventoryFromPedNative{}, inventoryCountNative{};
int readFound(U32 hash) {
    if(!foundNative||!hash)return -1;
    api->init(foundNative);
    api->push(hash);
    const U64* result=api->call();
    if(!result)return -1;
    I32 count;
    std::memcpy(&count,result,sizeof(count));
    return count<0?-1:count;
}
int readInventoryCount(U32 item) {
    static bool diagnosed=false;
    if(!playerPedNative||!inventoryFromPedNative||!inventoryCountNative||!item)return -1;
    api->init(playerPedNative);
    const U64* ped=api->call();
    if(!ped||!(ped[0]|ped[1])){
        if(!diagnosed&&api->log){api->log("Collectors Map: inventory diagnostic: player ped unavailable");diagnosed=true;}
        return -1;
    }
    api->init(inventoryFromPedNative);
    api->push(ped[0]);
    api->push(ped[1]);
    const U64* inventory=api->call();
    if(!inventory){
        if(!diagnosed&&api->log){api->log("Collectors Map: inventory diagnostic: inventory native returned no result");diagnosed=true;}
        return -1;
    }
    I32 id;
    std::memcpy(&id,inventory,sizeof(id));
    // Inventory IDs are tagged handles (e.g. 0xC0000002), so valid IDs
    // appear negative when interpreted as int32. Only 0 and -1 mean absent.
    if(id==0||id==-1){
        if(!diagnosed&&api->log){char msg[160];std::snprintf(msg,sizeof(msg),"Collectors Map: inventory diagnostic: ped=%016llX/%016llX inventory=%d item=%08X",static_cast<unsigned long long>(ped[0]),static_cast<unsigned long long>(ped[1]),id,item);api->log(msg);diagnosed=true;}
        return -1;
    }
    api->init(inventoryCountNative);
    api->push(static_cast<U32>(id));
    api->push(item);
    api->push(0);
    const U64* result=api->call();
    if(!result)return -1;
    I32 count;
    std::memcpy(&count,result,sizeof(count));
    if(!diagnosed&&api->log){char msg[160];std::snprintf(msg,sizeof(msg),"Collectors Map: inventory diagnostic: inventory=%d item=%08X raw=%016llX count=%d",id,item,static_cast<unsigned long long>(result[0]),count);api->log(msg);diagnosed=true;}
    return count<0?-1:count;
}
// ScriptHook owns the native result buffer. Copy each result before
// dispatching another query and publish the complete pose in one operation.
struct RadarPose {
    float x{},y{},yaw{};
    ULONGLONG sampled{};
};
SRWLOCK poseLock=SRWLOCK_INIT;
RadarPose latest{};
void publishPose(RadarPose p) {
    AcquireSRWLockExclusive(&poseLock);
    latest=p;
    ReleaseSRWLockExclusive(&poseLock);
}
struct RadarQueries {
    U64 ped{},coords{},heading{},rendering{},visible{},timer{};
    ULONGLONG wakeAt{};
    U32 lastTimer{};
    bool ready{};
    void bind(){
        ped=available(engine("PLAYER_PED_ID"),0x6471F11FF69D8A77ULL);
        coords=available(engine("GET_ENTITY_COORDS"),0x6C660BB25792A0F9ULL);
        heading=available(engine("GET_ENTITY_HEADING"),0x91D0AAF83DCF226AULL);
        rendering=available(engine("IS_GAMEPLAY_CAM_RENDERING"),0xB7CB1BED799F158EULL);
        visible=available(engine("IS_SCREEN_FADED_IN"),0x0430B50DC8065BD9ULL);
        timer=available(engine("GET_GAME_TIMER"),0x582C0998B0981713ULL);
        ready=ped&&coords&&heading&&rendering&&visible&&timer;
        if(!ready&&api->log)api->log("Collectors Map: minimap queries unavailable");
    }
    U32 scalar(U64 key){
        api->init(key);
        const auto* result=api->call();
        return result?U32(*result):0;
    }
    RadarPose sample(){
        if(!scalar(rendering)||!scalar(visible))return {};
        U32 tick=scalar(timer);
        if(!tick||tick==lastTimer)return {};
        lastTimer=tick;
        // On this build entity handles span two VM cells. GET_ENTITY_COORDS
        // consumes those two cells and a boolean. Vector results are packed.
        api->init(ped);
        const auto* handle=api->call();
        if(!handle||!(handle[0]|handle[1]))return {};
        U64 a=handle[0],b=handle[1];
        api->init(coords);api->push(a);api->push(b);api->push(1);
        const auto* xyz=api->call();
        if(!xyz)return {};
        float pos[3],yaw{};
        std::memcpy(pos,xyz,sizeof(pos));
        // Radar orientation follows the player, not the free gameplay camera.
        // GTA VI 1.0.2.1 returns entity heading in radians from north (+Y).
        api->init(heading);api->push(a);api->push(b);
        const auto* angle=api->call();
        if(!angle)return {};
        std::memcpy(&yaw,angle,sizeof(yaw));
        if(!std::isfinite(pos[0])||!std::isfinite(pos[1])||
           !std::isfinite(yaw)||std::abs(yaw)>7.0f||
           (!pos[0]&&!pos[1]))return {};
        return {pos[0],pos[1],yaw,GetTickCount64()};
    }
    bool update(){
        if(!ready||!collectors_minimap_enabled()){
            publishPose({});
            return false;
        }
        auto p=sample();
        // A timer that hasn't advanced yet or a transient non-gameplay
        // camera frame isn't a new position. Keep the last valid pose until
        // its normal freshness timeout instead of clearing the radar layer.
        if(!p.sampled)return false;
        publishPose(p);
        if(p.sampled&&p.sampled>=wakeAt){
            wakeAt=p.sampled+500;
            collectors_minimap_wake();
        }
        return p.sampled!=0;
    }
};
struct Functions {
    U64 waypoint;
    RadarQueries radar;
    void bind() {
        radar.bind();
        foundNative=available(engine("_COLLECTABLE_GET_NUM_FOUND"),0xB2C37E9607C2C225ULL);
        playerPedNative=available(engine("PLAYER_PED_ID"),0x6471F11FF69D8A77ULL);
        inventoryFromPedNative=available(engine("_INVENTORY_GET_INVENTORY_ID_FROM_PED"),0x5C09919CEC2DCB5DULL);
        inventoryCountNative=available(engine("_INVENTORY_GET_INVENTORY_ITEM_COUNT_WITH_ITEMID"),0x0368842118780FA2ULL);
        if(api->log)api->log(inventoryFromPedNative&&inventoryCountNative
            ?"Collectors Map: live inventory progress available"
            :"Collectors Map: live inventory progress unavailable");
        if(api->log)api->log(foundNative?"Collectors Map: read-only progress available":"Collectors Map: progress unavailable");
        // VISE HUD::_SET_NEW_WAYPOINT_AT_COORD is listed as an unnamed
        // four-cell function in shvi/natives/1794606036.json, RVA 044C3730.
        waypoint = available(engine("_0x43D5F41AED047FF0"), 0x43D5F41AED047FF0ULL);
        if (!waypoint && api->native_exists(engine("_SET_NEW_WAYPOINT_AT_COORD")) == 1)
            waypoint = engine("_SET_NEW_WAYPOINT_AT_COORD");
    }
};
U64 cell(float value) {
    U32 bits;
    std::memcpy(&bits, &value, sizeof(value));
    return bits;
}
void script(void*) {

    Functions fn{};

    bool bound=false;
    ULONGLONG progressAt=0;
    for (;;) {
        if (api->blocked() || api->build() != build) {
            publishPose({});
            api->wait(250);
            continue;
        }
        if (!bound) {
            fn.bind();
            bound=true;
            if (api->log && !fn.waypoint) api->log("Collectors Map: waypoint unavailable on this build");
        }
        float x = 0, y = 0;
        if (fn.waypoint && collectors_map_take_waypoint(&x,&y) && std::isfinite(x) && std::isfinite(y)) {
            // Four separate VM cells on 1.0.2.1, including flags.
            api->init(fn.waypoint);
            api->push(cell(x));
            api->push(cell(y));
            api->push(0);
            api->push(0);
            (void)api->call();
            if (api->log) api->log("Collectors Map: native waypoint dispatched");
        }

        auto now=GetTickCount64();
        if((foundNative||(playerPedNative&&inventoryFromPedNative&&inventoryCountNative))&&now>=progressAt){
            progressAt=now+100;
            if(foundNative)collectors_progress_tick(readFound);
            if(playerPedNative&&inventoryFromPedNative&&inventoryCountNative)
                collectors_inventory_progress_tick(readInventoryCount);
        }
        api->wait(fn.radar.update()?30:100);
    }
}
} // namespace

extern "C" int collectors_minimap_pose(float* x,float* y,float* yaw){
    AcquireSRWLockShared(&poseLock);
    auto p=latest;
    ReleaseSRWLockShared(&poseLock);
    if(!p.sampled||GetTickCount64()-p.sampled>175)return 0;
    *x=p.x;*y=p.y;*yaw=p.yaw;
    return 1;
}

extern "C" int collectors_attach_markers() {
    if (api) return 0;
    if (GetModuleHandleW(L"collectors-map.asi")) return 2;
    auto shvi=GetModuleHandleW(L"ScriptHookVI.dll");
    if (!shvi) return 1;
    const Api* (*get_api)(U32)=nullptr;
    resolve(shvi,"shvi_get_api",get_api);
    if (!get_api) return -5;
    const Api* supplied=get_api(1);
    if (!supplied || supplied->size < sizeof(Api) || supplied->major != 1 || supplied->minor < 12 ||
        !supplied->build || !supplied->blocked ||
        !supplied->register_script || !supplied->unregister_module || !supplied->wait ||
        !supplied->init || !supplied->push || !supplied->call || !supplied->native_exists)
        return -5;
    if (supplied->blocked() || supplied->build()!=build) return -7;
    if (!GetModuleHandleExW(GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS |
                            GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
                            reinterpret_cast<LPCWSTR>(&plugin), &plugin)) return -6;
    api = supplied;
    const int status = api->register_script(plugin, &script, nullptr);
    if (status != 0) { api = nullptr; return status; }
    if(api->register_present){
        int rc=api->register_present(collectors_present,nullptr);
        if(api->log)api->log(rc?"Collectors Map: present callback unavailable":"Collectors Map: present callback registered");
    }
    if (api->log) api->log("Collectors Map: manual waypoint bridge loaded");
    return 0;
}

// The mapping callback and the script stay installed for the title lifetime.

// Read only Right, only while the map is active. Borrow the existing SDL
// gamepad without opening devices, consuming events or changing mappings.
extern "C" int collectors_right_down(){
    DWORD pid=0;
    HWND foreground=GetForegroundWindow();
    if(!foreground || !GetWindowThreadProcessId(foreground,&pid) ||
       pid!=GetCurrentProcessId())return -1;
    if((GetAsyncKeyState(VK_RIGHT)|GetAsyncKeyState(VK_GAMEPAD_DPAD_RIGHT))&0x8000)return 1;
    // Some hosts expose the active controller through XInput only.
    // Borrow the existing player-one state, without loading a new input stack.
    static auto state=[](){
        decltype(&XInputGetState) get{};
        HMODULE module{};
        for(auto name:{L"xinput1_4.dll",L"xinput1_3.dll",L"xinput9_1_0.dll"}){
            if(GetModuleHandleExW(0,name,&module)){
                resolve(module,"XInputGetState",get);
                if(get)break;
            }
        }
        return get;
    }();
    XINPUT_STATE input{};
    if(state && state(0,&input)==ERROR_SUCCESS &&
       (input.Gamepad.wButtons & XINPUT_GAMEPAD_DPAD_RIGHT))return 1;
    struct Pad {
        void (*lock)(){}; void (*unlock)(){};
        void* (*player)(int){};
        U32* (*ids)(int*){};
        void* (*fromId)(U32){};
        bool (*button)(void*,int){};
        void (*release)(void*){};
        U32 id{};
        ULONGLONG retry{};
        Pad(){
            HMODULE s{};
            if(!GetModuleHandleExW(0,L"SDL3.dll",&s))return;
            resolve(s,"SDL_LockJoysticks",lock);
            resolve(s,"SDL_UnlockJoysticks",unlock);
            resolve(s,"SDL_GetGamepadFromPlayerIndex",player);
            resolve(s,"SDL_GetGamepads",ids);
            resolve(s,"SDL_GetGamepadFromID",fromId);
            resolve(s,"SDL_GetGamepadButton",button);
            resolve(s,"SDL_free",release);
        }
        bool down(){
            if(!lock||!unlock||!player||!ids||!fromId||!button||!release)return false;
            lock();
            void* pad=player(0);
            if(!pad && id)pad=fromId(id);
            if(!pad && GetTickCount64()>=retry){
                retry=GetTickCount64()+1000;
                int count=0;
                auto list=ids(&count);
                if(list){
                    for(int i=0;i<count && !pad;++i){
                        pad=fromId(list[i]);
                        if(pad)id=list[i];
                    }
                    release(list);
                }
            }
            bool pressed=pad && button(pad,14); // SDL_GAMEPAD_BUTTON_DPAD_RIGHT
            unlock();
            return pressed;
        }
    };
    static Pad pad;
    return pad.down();
}
