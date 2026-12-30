/* A stand-in for DirectInput 8 with one force feedback wheel, for the ignored test in src/native/dinput.rs. Not part of
 * the mod. It keeps DirectInput's rule that only one device object may hold a wheel exclusively, and its driver has the
 * 16-bit millisecond timer Biqjunior's Simagic seems to have. */
#define DIRECTINPUT_VERSION 0x0800
#define COBJMACROS
#define INITGUID
#include <windows.h>
#include <dinput.h>
#include <stdio.h>
#include <string.h>

DEFINE_GUID(WHEEL, 0x12345678, 0x1111, 0x2222, 0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0x99, 0xaa);
#define VIDPID MAKELONG(0x3670, 0x0500)

typedef struct {
    DWORD kind, duration, flags, gain, trigger, axes, axis[3];
    LONG direction[3];
    DWORD size;
    LONG params[18];
    DWORD started, pushes;
} Seen;
typedef struct Dev Dev;
typedef struct {
    IDirectInputEffectVtbl *v;
    LONG refs;
    Dev *dev;
    Seen s;
    ULONGLONG at;
    int used, loaded;
} Eff;
struct Dev {
    IDirectInputDevice8WVtbl *v;
    LONG refs;
    DWORD level;
    int format, held, lost;
};
typedef struct { IDirectInput8WVtbl *v; LONG refs; } Inp;

static Eff effects[32];
static Dev *owner;
static ULONGLONG clock_ms;
static LONG steer; /* SDL asks for -32768 to 32767 */

static HRESULT need(Dev *d) {
    if (d->lost) { d->lost = 0; return DIERR_INPUTLOST; }
    if (!d->held) return DIERR_NOTACQUIRED;
    if (!(d->level & DISCL_EXCLUSIVE)) return DIERR_NOTEXCLUSIVEACQUIRED;
    return DI_OK;
}
static void unload(Dev *d) { for (int i = 0; i < 32; i++) if (effects[i].used && effects[i].dev == d) effects[i].loaded = 0, effects[i].s.started = 0; }

/* effect */
static HRESULT WINAPI e_qi(IDirectInputEffect *e, REFIID i, void **o) { *o = NULL; return E_NOINTERFACE; }
static ULONG WINAPI e_add(IDirectInputEffect *e) { return ++((Eff *)e)->refs; }
static ULONG WINAPI e_rel(IDirectInputEffect *e) { Eff *f = (Eff *)e; if (--f->refs == 0) f->used = 0; return f->refs; }
static HRESULT WINAPI e_init(IDirectInputEffect *e, HINSTANCE h, DWORD v, REFGUID g) { return DI_OK; }
static HRESULT WINAPI e_guid(IDirectInputEffect *e, GUID *g) { return E_NOTIMPL; }
static HRESULT WINAPI e_get(IDirectInputEffect *e, DIEFFECT *x, DWORD f) { return E_NOTIMPL; }
static HRESULT take(Eff *f, const DIEFFECT *x, DWORD what) {
    Seen *s = &f->s;
    if (x->dwSize != sizeof(DIEFFECT)) return DIERR_INVALIDPARAM;
    if (what & DIEP_DURATION) s->duration = x->dwDuration;
    if (what & DIEP_GAIN) s->gain = x->dwGain;
    if (what & DIEP_TRIGGERBUTTON) s->trigger = x->dwTriggerButton;
    if (what & DIEP_AXES) { s->axes = x->cAxes; memcpy(s->axis, x->rgdwAxes, 4 * x->cAxes); }
    if (what & DIEP_DIRECTION) { s->flags = x->dwFlags; memcpy(s->direction, x->rglDirection, 4 * x->cAxes); }
    if (what & DIEP_TYPESPECIFICPARAMS) {
        if (x->cbTypeSpecificParams > sizeof(s->params)) return DIERR_INVALIDPARAM;
        s->size = x->cbTypeSpecificParams;
        memcpy(s->params, x->lpvTypeSpecificParams, s->size);
    }
    return DI_OK;
}
static HRESULT WINAPI e_set(IDirectInputEffect *e, const DIEFFECT *x, DWORD what) {
    Eff *f = (Eff *)e;
    HRESULT r = need(f->dev);
    if (FAILED(r)) return r;
    r = take(f, x, what);
    if (SUCCEEDED(r)) f->loaded = 1;
    return r;
}
static HRESULT WINAPI e_start(IDirectInputEffect *e, DWORD n, DWORD fl) {
    Eff *f = (Eff *)e;
    HRESULT r = need(f->dev);
    if (FAILED(r)) return r;
    f->loaded = 1; f->s.started = 1; f->at = clock_ms;
    return DI_OK;
}
static HRESULT WINAPI e_stop(IDirectInputEffect *e) { HRESULT r = need(((Eff *)e)->dev); if (SUCCEEDED(r)) ((Eff *)e)->s.started = 0; return r; }
static HRESULT WINAPI e_status(IDirectInputEffect *e, DWORD *s) { HRESULT r = need(((Eff *)e)->dev); *s = ((Eff *)e)->s.started ? DIEGES_PLAYING : 0; return r; }
static HRESULT WINAPI e_down(IDirectInputEffect *e) { ((Eff *)e)->loaded = 1; return DI_OK; }
static HRESULT WINAPI e_unload(IDirectInputEffect *e) { ((Eff *)e)->loaded = 0; ((Eff *)e)->s.started = 0; return DI_OK; }
static HRESULT WINAPI e_esc(IDirectInputEffect *e, DIEFFESCAPE *x) { return E_NOTIMPL; }
static IDirectInputEffectVtbl ev = {e_qi, e_add, e_rel, e_init, e_guid, e_get, e_set, e_start, e_stop, e_status, e_down, e_unload, e_esc};

/* device */
#define D ((Dev *)d)
#define DD IDirectInputDevice8W *d
static HRESULT WINAPI d_qi(DD, REFIID i, void **o) { *o = NULL; return E_NOINTERFACE; }
static ULONG WINAPI d_add(DD) { return ++D->refs; }
static HRESULT WINAPI d_unacq(DD) { if (owner == D) owner = NULL; int was = D->held; D->held = 0; unload(D); return was ? DI_OK : DI_NOEFFECT; }
static ULONG WINAPI d_rel(DD) { LONG r = --D->refs; if (!r) { d_unacq(d); HeapFree(GetProcessHeap(), 0, d); } return r; }
static HRESULT WINAPI d_caps(DD, DIDEVCAPS *c) {
    DWORD n = c->dwSize; memset(c, 0, n); c->dwSize = n;
    c->dwFlags = DIDC_ATTACHED | DIDC_FORCEFEEDBACK; c->dwDevType = DI8DEVTYPE_DRIVING | DIDEVTYPE_HID; c->dwAxes = 1; c->dwButtons = 1;
    return DI_OK;
}
static HRESULT WINAPI d_objs(DD, LPDIENUMDEVICEOBJECTSCALLBACKW cb, void *p, DWORD what) {
    DIDEVICEOBJECTINSTANCEW o; memset(&o, 0, sizeof o); o.dwSize = sizeof o;
    if (what & DIDFT_AXIS) {
        o.guidType = GUID_XAxis; o.dwType = DIDFT_ABSAXIS | DIDFT_MAKEINSTANCE(0) | DIDFT_FFACTUATOR; o.dwFlags = DIDOI_FFACTUATOR;
        if (!cb(&o, p)) return DI_OK;
    }
    if (what & DIDFT_BUTTON) { o.guidType = GUID_Button; o.dwType = DIDFT_PSHBUTTON | DIDFT_MAKEINSTANCE(0); o.dwFlags = 0; o.dwOfs = DIJOFS_BUTTON0; cb(&o, p); }
    return DI_OK;
}
static HRESULT WINAPI d_getp(DD, REFGUID g, DIPROPHEADER *h) {
    if (g == DIPROP_VIDPID) { ((DIPROPDWORD *)h)->dwData = VIDPID; return DI_OK; }
    if (g == DIPROP_PRODUCTNAME) { wcscpy(((DIPROPSTRING *)h)->wsz, L"Stand-in wheel"); return DI_OK; }
    if (g == DIPROP_GUIDANDPATH) { wcscpy(((DIPROPGUIDANDPATH *)h)->wszPath, L"\\\\?\\hid#vid_3670&pid_0500#1"); return DI_OK; }
    return DIERR_UNSUPPORTED;
}
static HRESULT WINAPI d_setp(DD, REFGUID g, const DIPROPHEADER *h) { if (g == DIPROP_AUTOCENTER && D->held) return DIERR_ACQUIRED; return DI_OK; }
static HRESULT WINAPI d_acq(DD) {
    if (!D->format) return DIERR_INVALIDPARAM;
    if (D->held) return S_FALSE;
    if ((D->level & DISCL_EXCLUSIVE) && owner && owner != D) return DIERR_OTHERAPPHASPRIO;
    if (D->level & DISCL_EXCLUSIVE) owner = D;
    D->held = 1; D->lost = 0;
    return DI_OK;
}
static HRESULT WINAPI d_state(DD, DWORD n, void *p) {
    if (!D->held) return DIERR_NOTACQUIRED;
    memset(p, 0, n); memcpy(p, &steer, 4);
    if (n >= sizeof(DIJOYSTATE2)) memset(((DIJOYSTATE2 *)p)->rgdwPOV, 0xff, 16);
    return DI_OK;
}
static LONG told = 0x7fffffff; static DWORD seq;
static HRESULT WINAPI d_data(DD, DWORD sz, DIDEVICEOBJECTDATA *o, DWORD *n, DWORD fl) {
    if (!D->held) return DIERR_NOTACQUIRED;
    DWORD room = *n; *n = 0;
    if (room && o && told != steer) { told = steer; memset(o, 0, sz); o->dwOfs = 0; o->dwData = steer; o->dwSequence = ++seq; *n = 1; }
    return DI_OK;
}
static HRESULT WINAPI d_fmt(DD, const DIDATAFORMAT *f) { if (f->dwSize != sizeof *f || f->dwObjSize != sizeof(DIOBJECTDATAFORMAT)) return DIERR_INVALIDPARAM; D->format = 1; return DI_OK; }
static HRESULT WINAPI d_ev(DD, HANDLE h) { return DI_OK; }
static HRESULT WINAPI d_coop(DD, HWND w, DWORD l) { if (!IsWindow(w)) return E_HANDLE; if (D->held) return DIERR_ACQUIRED; D->level = l; return DI_OK; }
static HRESULT WINAPI d_oinfo(DD, DIDEVICEOBJECTINSTANCEW *o, DWORD a, DWORD b) { return E_NOTIMPL; }
static void instance(DIDEVICEINSTANCEW *i) {
    memset(i, 0, sizeof *i); i->dwSize = sizeof *i; i->guidInstance = WHEEL;
    GUID p = {VIDPID, 0, 0, {0, 0, 'P', 'I', 'D', 'V', 'I', 'D'}}; i->guidProduct = p;
    i->dwDevType = DI8DEVTYPE_DRIVING | DIDEVTYPE_HID; wcscpy(i->tszInstanceName, L"Stand-in wheel"); wcscpy(i->tszProductName, L"Stand-in wheel");
}
static HRESULT WINAPI d_info(DD, DIDEVICEINSTANCEW *i) { if (i->dwSize != sizeof *i) return DIERR_INVALIDPARAM; instance(i); return DI_OK; }
static HRESULT WINAPI d_panel(DD, HWND w, DWORD f) { return DI_OK; }
static HRESULT WINAPI d_init(DD, HINSTANCE h, DWORD v, REFGUID g) { return DI_OK; }
static HRESULT WINAPI d_create(DD, REFGUID g, const DIEFFECT *x, IDirectInputEffect **o, IUnknown *u) {
    static const GUID *kinds[] = {&GUID_ConstantForce, &GUID_Spring, &GUID_Damper, &GUID_Sine};
    HRESULT r = need(D);
    if (FAILED(r)) return r;
    for (int i = 0; i < 32; i++) if (!effects[i].used) {
        Eff *f = &effects[i]; memset(f, 0, sizeof *f); f->v = &ev; f->refs = 1; f->dev = D;
        for (int k = 0; k < 4; k++) if (IsEqualGUID(g, kinds[k])) f->s.kind = k + 1;
        r = take(f, x, DIEP_ALLPARAMS);
        if (FAILED(r) || !f->s.kind) return DIERR_INVALIDPARAM;
        f->used = f->loaded = 1; *o = (IDirectInputEffect *)f;
        return DI_OK;
    }
    return DIERR_DEVICEFULL;
}
static HRESULT WINAPI d_effs(DD, LPDIENUMEFFECTSCALLBACKW cb, void *p, DWORD t) {
    const GUID *kinds[] = {&GUID_ConstantForce, &GUID_Spring, &GUID_Damper, &GUID_Sine};
    for (int k = 0; k < 4; k++) { DIEFFECTINFOW i; memset(&i, 0, sizeof i); i.dwSize = sizeof i; i.guid = *kinds[k]; if (!cb(&i, p)) break; }
    return DI_OK;
}
static HRESULT WINAPI d_effi(DD, DIEFFECTINFOW *i, REFGUID g) { return E_NOTIMPL; }
static HRESULT WINAPI d_ffs(DD, DWORD *s) { *s = 0; return DI_OK; }
static HRESULT WINAPI d_cmd(DD, DWORD c) { HRESULT r = need(D); if (SUCCEEDED(r) && (c & (DISFFC_RESET | DISFFC_STOPALL))) for (int i = 0; i < 32; i++) effects[i].s.started = 0; return r; }
static HRESULT WINAPI d_enc(DD, LPDIENUMCREATEDEFFECTOBJECTSCALLBACK cb, void *p, DWORD f) { return DI_OK; }
static HRESULT WINAPI d_esc(DD, DIEFFESCAPE *x) { return E_NOTIMPL; }
static HRESULT WINAPI d_poll(DD) { return D->held ? DI_NOEFFECT : DIERR_NOTACQUIRED; }
static HRESULT WINAPI d_send(DD, DWORD a, const DIDEVICEOBJECTDATA *b, DWORD *c, DWORD e) { return E_NOTIMPL; }
static HRESULT WINAPI d_eff(DD, LPCWSTR n, LPDIENUMEFFECTSINFILECALLBACK cb, void *p, DWORD f) { return E_NOTIMPL; }
static HRESULT WINAPI d_wef(DD, LPCWSTR n, DWORD a, DIFILEEFFECT *b, DWORD f) { return E_NOTIMPL; }
static HRESULT WINAPI d_bam(DD, DIACTIONFORMATW *a, LPCWSTR n, DWORD f) { return E_NOTIMPL; }
static HRESULT WINAPI d_sam(DD, DIACTIONFORMATW *a, LPCWSTR n, DWORD f) { return E_NOTIMPL; }
static HRESULT WINAPI d_img(DD, DIDEVICEIMAGEINFOHEADERW *a) { return E_NOTIMPL; }
static IDirectInputDevice8WVtbl dv = {d_qi, d_add, d_rel, d_caps, d_objs, d_getp, d_setp, d_acq, d_unacq, d_state, d_data, d_fmt, d_ev, d_coop, d_oinfo, d_info,
    d_panel, d_init, d_create, d_effs, d_effi, d_ffs, d_cmd, d_enc, d_esc, d_poll, d_send, d_eff, d_wef, d_bam, d_sam, d_img};

/* DirectInput and its factory */
#define II IDirectInput8W *i
static HRESULT WINAPI i_qi(II, REFIID r, void **o) { *o = i; ((Inp *)i)->refs++; return S_OK; }
static ULONG WINAPI i_add(II) { return ++((Inp *)i)->refs; }
static ULONG WINAPI i_rel(II) { LONG r = --((Inp *)i)->refs; if (!r) HeapFree(GetProcessHeap(), 0, i); return r; }
static HRESULT WINAPI i_dev(II, REFGUID g, IDirectInputDevice8W **o, IUnknown *u) {
    if (!IsEqualGUID(g, &WHEEL)) return DIERR_DEVICENOTREG;
    Dev *d = HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY, sizeof *d); d->v = &dv; d->refs = 1; *o = (IDirectInputDevice8W *)d; return DI_OK;
}
static HRESULT WINAPI i_enum(II, DWORD t, LPDIENUMDEVICESCALLBACKW cb, void *p, DWORD f) { DIDEVICEINSTANCEW x; instance(&x); cb(&x, p); return DI_OK; }
static HRESULT WINAPI i_stat(II, REFGUID g) { return DI_OK; }
static HRESULT WINAPI i_pan(II, HWND w, DWORD f) { return DI_OK; }
static HRESULT WINAPI i_ini(II, HINSTANCE h, DWORD v) { return DI_OK; }
static HRESULT WINAPI i_find(II, REFGUID g, LPCWSTR n, GUID *o) { return E_NOTIMPL; }
static HRESULT WINAPI i_sem(II, LPCWSTR n, DIACTIONFORMATW *a, LPDIENUMDEVICESBYSEMANTICSCBW cb, void *p, DWORD f) { return E_NOTIMPL; }
static HRESULT WINAPI i_cfg(II, LPDICONFIGUREDEVICESCALLBACK cb, DICONFIGUREDEVICESPARAMSW *a, DWORD f, void *p) { return E_NOTIMPL; }
static IDirectInput8WVtbl iv = {i_qi, i_add, i_rel, i_dev, i_enum, i_stat, i_pan, i_ini, i_find, i_sem, i_cfg};
static HRESULT WINAPI f_qi(IClassFactory *f, REFIID r, void **o) { *o = f; return S_OK; }
static ULONG WINAPI f_ref(IClassFactory *f) { return 1; }
static HRESULT WINAPI f_make(IClassFactory *f, IUnknown *u, REFIID r, void **o) { Inp *n = HeapAlloc(GetProcessHeap(), HEAP_ZERO_MEMORY, sizeof *n); n->v = &iv; n->refs = 1; *o = n; return S_OK; }
static HRESULT WINAPI f_lock(IClassFactory *f, BOOL b) { return S_OK; }
static IClassFactoryVtbl fv = {f_qi, f_ref, f_ref, f_make, f_lock};
static IClassFactory factory = {&fv};
__declspec(dllexport) HRESULT WINAPI DllGetClassObject(REFCLSID c, REFIID r, void **o) { *o = &factory; return S_OK; }

/* for the test */
__declspec(dllexport) const Seen *fake_effect(int n) {
    for (int i = 0; i < 32; i++) if (effects[i].used && effects[i].loaded && n-- == 0) {
        Eff *f = &effects[i];
        DWORD ms = (f->s.duration / 1000) & 0xffff;
        f->s.pushes = f->s.started && (f->s.duration == INFINITE || clock_ms - f->at < ms);
        return &f->s;
    }
    return NULL;
}
__declspec(dllexport) void fake_set(int what, int v) {
    if (what == 0) clock_ms += v;
    if (what == 1 && owner) { Dev *d = owner; owner = NULL; d->held = 0; d->lost = 1; unload(d); }
    if (what == 3 && owner) { owner->level = DISCL_NONEXCLUSIVE | DISCL_BACKGROUND; owner = NULL; }
    if (what == 2) steer = v;
}
