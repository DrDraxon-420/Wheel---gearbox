// Tyre smoke for Wheel + Gearbox: a gas simulation of the air around the car, the trail it leaves, and the drawing of
// both. Plain compute shaders (shader model 6.0): nothing in here is tied to one make of graphics card.
//
// GPL-3.0-or-later, written for this mod, with parts of Volumetriks (pneus.hlsl and obstacles.hlsli, MIT, Copyright
// (c) 2026 ztaxEvador and robin00795, licenses/Volumetriks-MIT.txt): the fine grid with a wide trail behind it, the
// whirls at the tyres, the sharpened transport (MacCormack), the red and black pressure steps, young smoke that
// thickens, the four sizes of curls and how they are lit, the shadow on the road, how other cars push the smoke, and the
// dust off loose ground with the bits that fly (since 0.61.0).
//
// Two grids. The fine one, 128 x 128 x 64 cells of 12.5 cm, goes with the car: there the air is really simulated. The
// wide one, 256 x 256 x 32 cells of 37.5 cm, holds the trail, which only drifts, curls and thins. A cell belongs to a
// fixed place in the world and is stored at that place modulo the grid's size, so a grid follows the car without the
// smoke being copied or blurred: only the cells that come in are new.
//
// Compile with src/smoke/build-shaders.sh after a change; the mod carries the compiled result.

static const int3 FN = int3(128, 128, 64), WN = int3(256, 256, 32);
static const float FC = 0.125, WC = 0.375;
static const float3 FS = float3(FN) * FC, WS = float3(WN) * WC;
#define CARS 6

cbuffer Frame : register(b0) {
    int3 Org; float Dt;                 // the fine grid's lowest cell, in its own world cells
    int3 OrgBefore; float Time;
    int3 Wide; float Spare;               // the wide grid's
    int3 WideBefore; float Cars;
    float3 CarAt; float HalfW;          // the body's middle and half sizes
    float3 CarRight; float HalfL;
    float3 CarFwd; float HalfH;
    float3 CarUp; float Ground;
    float3 CarVel; float YawRate;
    float4 Wheel[4];                    // where the tyre meets the road; how much it smokes (0..1)
    float4 WheelBefore[4];              // the same place a frame ago; the wheel's radius
    float4 Throw[4];                    // the speed the tyre throws its smoke at; the speed of its tread over the axle
    float3 CamAt; float TanX;
    float3 CamRight; float TanY;
    float3 CamUp; float DepthA;         // distance = DepthB / (depth + DepthA)
    float3 CamFwd; float DepthB;
    uint2 Render; uint2 Low;
    float3 BoxLo; float Thick;          // the part of the world that can hold smoke now
    float3 BoxHi; float Bright;
    uint FrameNo; uint Reset; float AmbientKeep; float HasCar;
    float3 LightDir; float Shade;       // to the sun or the moon; how dark the shadow on the road is
    float2 Slope; float Fade; float Spare2;   // how much the road rises to the east and to the north; seconds tyre smoke lasts
    float4 Other[CARS * 4];             // other cars: middle, half width; right, half length; forward, half height; speed
    float4 Dirt[4];                     // the dust off each tyre; how much it spins (0..1)
    float3 DustTint; float DustFollow;  // its colour, and how much it takes of the ground's
    float DustHalf; float DustThick; float Dusty; float Bits;   // Dusty: 0 none anywhere, 1 it starts now, 2 it goes on
    float GivesBack; float3 Spare3;
    float4 BitTint[8];
    float4 Bit[256];                    // place, radius; streak, what it is
};

Texture3D<float4> tVel : register(t0);      // the air's speed; 1 in a solid cell
Texture3D<float4> tCurl : register(t1);
Texture3D<float4> tGas : register(t2);      // smoke, heat, young smoke
Texture3D<float> tPress : register(t3);
Texture3D<float> tDiv : register(t4);
Texture3D<float4> tGuess : register(t5);
Texture3D<float4> tWide : register(t6);     // smoke, speed
Texture3D<float> tFineBrick : register(t7);
Texture3D<float> tWideBrick : register(t8);
Texture3D<float> tLight : register(t9);
Texture3D<float4> tNoise : register(t10);
Texture2D<float4> tAmbient : register(t11);
Texture2D<float4> tLow : register(t12);
Texture2D<float> tLowZ : register(t13);
Texture3D<float> tDust : register(t14);      // the trail's dust
Texture2D<float4> tScene : register(t15);
Texture2D<float> tDepth : register(t16);
#ifdef __spirv__                            // Vulkan (WingVIn): the pictures have more formats than HLSL can name
#define ANY [[vk::image_format("unknown")]]
#else
#define ANY
#endif
ANY RWTexture3D<float4> u3x4 : register(u0);
ANY RWTexture3D<float> u3x1 : register(u0);
ANY RWTexture2D<float4> u2x4 : register(u0);
ANY RWTexture2D<float> u2x1 : register(u1);
ANY RWTexture3D<float> uPress : register(u1);
ANY RWTexture3D<float> uDust : register(u1);
SamplerState Wrap : register(s0);           // linear, repeating: what makes the wrapped grids read as one piece

// ---------------------------------------------------------------------------------------------- the grids
int3 slot(int3 c) { return c & (FN - 1); }
int3 cellOf(uint3 id) { return Org + ((int3(id) - Org) & (FN - 1)); }   // the world cell stored at `id`
int3 wideCellOf(uint3 id) { return Wide + ((int3(id) - Wide) & (WN - 1)); }
float3 middle(int3 c) { return (float3(c) + 0.5) * FC; }
bool inFine(int3 c, int3 org) { int3 d = c - org; return all(d >= 0) && all(d < FN); }
bool holds(float3 p, int3 org) { float3 d = p / FC - float3(org); return all(d >= 0.5) && all(d <= float3(FN) - 0.5); }
bool wideHolds(float3 p, int3 org) { float3 d = p / WC - float3(org); return all(d >= 0.5) && all(d <= float3(WN) - 0.5); }
// How much of a point is the fine grid's: 1 well inside, 0 at its edge.
float fineShare(float3 p, int3 org) {
    float3 lo = p - float3(org) * FC, hi = (float3(org + FN)) * FC - p;
    float2 d = min(lo.xy, hi.xy);
    return lo.z < FC * 0.5 ? 0 : smoothstep(0.3, 1.9, min(min(d.x, d.y), hi.z));   // its floor is under the road
}
// Height over the road: a plane under the car, leaning as the car's tyres stand.
float height(float3 p) { return p.z - Ground - dot(Slope, clamp(p.xy - CarAt.xy, -25, 25)); }
float4 gasAt(float3 p) { return tGas.SampleLevel(Wrap, p / FS, 0); }
float4 wideAt(float3 p, int3 org) { return wideHolds(p, org) ? tWide.SampleLevel(Wrap, p / WS, 0) : 0; }
float dustFar(float3 p, int3 org) { return wideHolds(p, org) ? tDust.SampleLevel(Wrap, p / WS, 0) : 0; }
float dustWas(float3 p) { return Dusty > 1.5 ? dustFar(p, WideBefore) : 0; }
float3 noise(float3 p) { return tNoise.SampleLevel(Wrap, p, 0).xyz - 0.5; }
float4 grain(float3 p) {                                                    // smooth noise, one value a metre
    float3 c = floor(p), f = p - c;
    return tNoise.SampleLevel(Wrap, (c + f * f * (3 - 2 * f) + 0.5) / 64, 0);
}
// Tyre smoke thins out all the way to nothing: the thickest by the car (4) is gone about `Fade` seconds after the tyre left it,
// thin wisps sooner, and smoke high over the road goes faster.
float thinner(float s, float h) { return max(0, (s + 0.25) * exp(-Dt * 2.6 * lerp(1, 1.6, h) / max(Fade, 0.1)) - 0.25); }
float above(float3 p) { return smoothstep(0.8, 2.4, height(p)); }    // 0 near the road, 1 in the upper plume

// ---------------------------------------------------------------------------------------------- what stands in the way
float3 carSpeed(float3 p) { return CarVel + cross(float3(0, 0, YawRate), p - CarAt); }
float3 hub(int k) { return Wheel[k].xyz + CarUp * WheelBefore[k].w; }
// Distance outside the body's box (0 inside). The underside and the wheel arches of smoking tyres are open.
float bodyGap(float3 p) {
    if (HasCar < 0.5) return 1e3;
    float3 r = p - CarAt;
    float3 q = abs(float3(dot(r, CarRight), dot(r, CarFwd), dot(r, CarUp))) - float3(HalfW, HalfL, HalfH);
    float gap = length(max(q, 0));
    if (gap > 0) return gap;
    [unroll] for (int k = 0; k < 4; k++) {
        if (Wheel[k].w <= 0.001) continue;
        float3 a = p - hub(k);
        float along = dot(a, CarFwd), up = dot(a, CarUp), side = dot(a, CarRight);
        if (along * along + up * up < 0.20 && abs(side) < 0.35) return 0.02;
    }
    return 0;
}
int otherAt(float3 p) {
    [loop] for (int i = 0; i < int(Cars); i++) {
        float3 q = p - Other[i * 4].xyz;
        if (abs(dot(q, Other[i * 4 + 1].xyz)) < Other[i * 4].w && abs(dot(q, Other[i * 4 + 2].xyz)) < Other[i * 4 + 1].w
            && q.z > -Other[i * 4 + 2].w * 0.55 && q.z < Other[i * 4 + 2].w * 0.95) return i;
    }
    return -1;
}
bool solid(float3 p, float gap) { return height(p) < FC * 0.25 || gap <= 0 || otherAt(p) >= 0; }
float3 wallSpeed(float3 p) {
    if (height(p) < FC * 0.25) return 0;
    int i = otherAt(p);
    return i >= 0 ? Other[i * 4 + 3].xyz : carSpeed(p);
}
// Other cars push the air aside and pull some along behind them.
float3 pushed(float3 p, float3 v, float cell) {
    [loop] for (int i = 0; i < int(Cars); i++) {
        float3 q = p - Other[i * 4].xyz, right = Other[i * 4 + 1].xyz, fwd = Other[i * 4 + 2].xyz, vel = Other[i * 4 + 3].xyz;
        float speed = min(length(vel), 35);
        if (speed < 0.3 || any(abs(q) > float3(11, 11, 4))) continue;
        float3 at = float3(dot(q, right), dot(q, fwd), q.z), half3 = float3(Other[i * 4].w, Other[i * 4 + 1].w, Other[i * 4 + 2].w);
        float3 o = max(abs(at) - half3, 0);
        float shell = exp(-dot(o, o) / (0.65 + cell * cell));
        float3 aside = right * (at.x < 0 ? -1 : 1) * speed * 0.16 + float3(0, 0, speed * 0.025);
        v = lerp(v, vel * 0.75 + aside, shell * (1 - exp(-Dt * 6)));
        float2 dir = normalize(vel.xy + 1e-4);
        float along = dot(q.xy, dir), across = dot(q.xy, float2(-dir.y, dir.x)), behind = max(0, -along - half3.y);
        float wake = along < 0 ? exp(-behind * behind / 12 - across * across / 3 - q.z * q.z / 2) * min(speed, 15) : 0;
        v += (vel / speed * 0.45 + float3(-dir.y, dir.x, 0) * sin(behind * 2 - across) * 0.35 + float3(0, 0, 0.12)) * wake * Dt;
    }
    return v;
}
// The fresh air a passing car brings thins the smoke.
float thinned(float3 p, float cell) {
    float r = 0;
    [loop] for (int i = 0; i < int(Cars); i++) {
        float3 q = p - Other[i * 4].xyz;
        if (any(abs(q) > float3(8, 8, 3))) continue;
        float3 o = max(abs(float3(dot(q, Other[i * 4 + 1].xyz), dot(q, Other[i * 4 + 2].xyz), q.z)) - float3(Other[i * 4].w, Other[i * 4 + 1].w, Other[i * 4 + 2].w), 0);
        r += exp(-dot(o, o) / (0.22 + cell * cell * 0.5)) * min(length(Other[i * 4 + 3].xyz), 25) * 0.28;
    }
    return exp(-Dt * r);
}

// ---------------------------------------------------------------------------------------------- the air by the car
[numthreads(8, 8, 8)]
void Advect(uint3 id : SV_DispatchThreadID) {
    float3 p = middle(cellOf(id));
    float gap = bodyGap(p);
    if (solid(p, gap)) { u3x4[id] = float4(wallSpeed(p), 1); return; }
    float3 v = 0;
    float4 gas = 0;
    if (Reset == 0) {
        float3 here = holds(p, OrgBefore) ? tVel.SampleLevel(Wrap, p / FS, 0).xyz : wideAt(p, WideBefore).yzw;
        float3 back = p - here * Dt;
        float share = fineShare(back, OrgBefore);
        if (share < 1) v = wideAt(back, WideBefore).yzw;
        if (share > 0) v = lerp(v, tVel.SampleLevel(Wrap, back / FS, 0).xyz, share);
        if (holds(p, OrgBefore)) gas = gasAt(p);
    }
    float h = above(p);
    v *= exp(-Dt * 0.3);                                                    // the air's own drag
    v.z += Dt * (gas.y * 2.0 * lerp(0.45, 1, smoothstep(0.15, 0.85, height(p))) - gas.x * 0.03);
    float amount = saturate((gas.x + gas.z * 0.25 + gas.w * 0.8) * 1.5);
    if (amount > 0.002) {                                                   // eddies, only where there is smoke
        float3 e = noise(p * 0.030 + float3(0.013, -0.009, -0.021) * Time) * 9.0 + noise(p * 0.081 + float3(-0.02, 0.017, -0.034) * Time) * 8.0;
        v += e * lerp(0.7, 1.35, h) * amount * Dt;
    }
    if (gap < 1.2) v = lerp(v, carSpeed(p), 0.75 * exp(-gap * gap * 9) * (1 - exp(-Dt * 5)));
    [unroll] for (int k = 0; k < 4; k++) {
        float act = saturate(Wheel[k].w * 1.5);
        if (act <= 0.001) continue;
        float radius = max(WheelBefore[k].w, 0.2), side = (k & 1) ? 1 : -1;
        float3 r = p - hub(k);
        if (any(abs(r) > 2.2)) continue;
        float axis = dot(r, CarRight);
        float3 rad = r - CarRight * axis;
        // the turning tyre winds the air up around it
        float turn = -clamp(Throw[k].w / radius, -26, 26);
        float env = exp(-dot(rad, rad) / (radius * radius * 1.3) - axis * axis / 0.09) * act;
        v = lerp(v, carSpeed(p) * 0.5 + cross(CarRight, rad) * turn, env * (1 - exp(-Dt * 8)));
        // the rubber throws its smoke out of the contact patch
        float3 c = p - Wheel[k].xyz - float3(0, 0, 0.10);
        v = lerp(v, Throw[k].xyz, exp(-dot(c, c) / 0.13) * act * (1 - exp(-Dt * 18)));
        // and the air closes behind it in a whirl
        float speed = dot(CarVel, CarFwd), way = speed < -0.5 ? -1 : 1, along = dot(r, CarFwd) * way;
        float3 across = axis * CarRight + float3(0, 0, r.z - 0.05);
        float wake = (1 - smoothstep(-0.6, 0.15, along)) * exp(-along * along / 1.6 - dot(across, across) / (0.8 * radius * radius));
        v += cross(CarFwd * way, across) * (-side) * wake * act * Dt * 5 * (1 + min(abs(speed), 20) * 0.12);
    }
    if (Dusty > 0.5) {                                                      // loose ground, torn up and thrown back in a sheaf
        float speed = dot(CarVel, CarFwd), way = speed < -0.5 ? -1 : 1, fast = min(length(CarVel), 25);
        [loop] for (int j = 0; j < 4; j++) {
            float a = Dirt[j].x, spin = Dirt[j].y;
            float3 r = p - Wheel[j].xyz - float3(0, 0, 0.2);
            if (a <= 0.01 || any(abs(r) > 2.2)) continue;
            float ax = dot(r, CarRight), al = dot(r, CarFwd) * way + 0.55;
            float env = exp(-ax * ax / 0.16 - al * al / 0.42 - (r.z - 0.12) * (r.z - 0.12) / 0.14) * saturate(a);
            float3 jet = CarVel * (0.42 - 0.25 * spin) - CarFwd * way * (1 + 5 * spin) + CarRight * (ax * 4) + float3(0, 0, 1.1 + 0.11 * fast + 2.0 * spin);
            jet += noise(p * 0.036 + float3(j * 0.11, Time * 0.08, Time * 0.05)) * float3(6, 6, 5) * (0.5 + fast * 0.07);
            v = lerp(v, jet, env * (1 - exp(-Dt * 16)));
        }
        if (gas.w > 0.002) {                                                // the air boils where it closes behind the car
            float3 q = p - CarAt;
            float al = -dot(q, CarFwd) * way - HalfL, ax = dot(q, CarRight), hz = height(p);
            if (al > -0.6 && al < 9 && abs(ax) < 2.6 && hz < 3.2) {
                float k = smoothstep(-0.6, 0.4, al) * exp(-max(al, 0) * max(al, 0) / 22 - ax * ax / 2.2 - hz * hz / 3.2);
                float3 e = noise(p * 0.0148 + float3(0, 0, -0.033) * Time) * 2 + noise(p * 0.033 + float3(0.042, 0, 0) * Time);
                v += (e + float3(0, 0, 0.12)) * k * fast * 3.2 * Dt;
            }
        }
    }
    v = pushed(p, v, FC);
    u3x4[id] = float4(v * min(1, 30 / max(length(v), 1e-3)), 0);
}

float4 velAt(int3 c) { return inFine(c, Org) ? tVel[slot(c)] : 0; }
[numthreads(8, 8, 8)]
void Curl(uint3 id : SV_DispatchThreadID) {
    int3 c = cellOf(id);
    float3 dx = velAt(c + int3(1, 0, 0)).xyz - velAt(c - int3(1, 0, 0)).xyz;
    float3 dy = velAt(c + int3(0, 1, 0)).xyz - velAt(c - int3(0, 1, 0)).xyz;
    float3 dz = velAt(c + int3(0, 0, 1)).xyz - velAt(c - int3(0, 0, 1)).xyz;
    float3 r = float3(dy.z - dz.y, dz.x - dx.z, dx.y - dy.x) / (2 * FC);
    u3x4[id] = float4(r, length(r));
}
float curlAt(int3 c) { return inFine(c, Org) ? tCurl[slot(c)].w : 0; }
// Gives small whirls back the strength a grid takes from them.
[numthreads(8, 8, 8)]
void Confine(uint3 id : SV_DispatchThreadID) {
    int3 c = cellOf(id);
    float4 v = tVel[id];
    if (v.w < 0.5) {
        float3 g = float3(curlAt(c + int3(1, 0, 0)) - curlAt(c - int3(1, 0, 0)), curlAt(c + int3(0, 1, 0)) - curlAt(c - int3(0, 1, 0)),
                          curlAt(c + int3(0, 0, 1)) - curlAt(c - int3(0, 0, 1)));
        float3 f = cross(g / max(length(g), 1e-4), tCurl[id].xyz) * lerp(0.65, 1.15, above(middle(c)));
        v.xyz += f * min(1, 12 / max(length(f), 1e-3)) * Dt;
    }
    u3x4[id] = v;
}
[numthreads(8, 8, 8)]
void Diverge(uint3 id : SV_DispatchThreadID) {
    int3 c = cellOf(id);
    if (Reset != 0 || !inFine(c, OrgBefore)) uPress[id] = 0;                // the rest starts from the last frame's
    float4 o = tVel[id];
    if (o.w > 0.5) { u3x1[id] = 0; return; }
    float3 a = float3(velAt(c + int3(1, 0, 0)).x, velAt(c + int3(0, 1, 0)).y, velAt(c + int3(0, 0, 1)).z);
    float3 b = float3(velAt(c - int3(1, 0, 0)).x, velAt(c - int3(0, 1, 0)).y, velAt(c - int3(0, 0, 1)).z);
    float3 edge = float3(cellOf(id) - Org);
    a = select(edge >= float3(FN) - 1, o.xyz, a);
    b = select(edge <= 0, o.xyz, b);
    u3x1[id] = dot(a - b, 1) / (2 * FC);
}
// Pressure: 0 outside the grid; a solid cell gives the cell's own back (nothing flows through it).
float near(int3 n, float here) {
    if (!inFine(n, Org)) return 0;
    int3 s = slot(n);
    return tVel[s].w > 0.5 ? here : uPress[s];
}
void relax(uint3 id, uint colour) {
    int3 s = int3(id.x * 2 + ((id.y + id.z + colour) & 1), id.yz);
    if (tVel[s].w > 0.5) { uPress[s] = 0; return; }
    int3 c = cellOf(s);
    float p = uPress[s];
    float sum = near(c + int3(1, 0, 0), p) + near(c - int3(1, 0, 0), p) + near(c + int3(0, 1, 0), p)
              + near(c - int3(0, 1, 0), p) + near(c + int3(0, 0, 1), p) + near(c - int3(0, 0, 1), p);
    uPress[s] = lerp(p, (sum - FC * FC * tDiv[s]) / 6, 1.7);
}
[numthreads(8, 8, 8)] void Red(uint3 id : SV_DispatchThreadID) { relax(id, 0); }
[numthreads(8, 8, 8)] void Black(uint3 id : SV_DispatchThreadID) { relax(id, 1); }
float pressAt(int3 n, float here) {
    if (!inFine(n, Org)) return 0;
    int3 s = slot(n);
    return tVel[s].w > 0.5 ? here : tPress[s];
}
[numthreads(8, 8, 8)]
void Project(uint3 id : SV_DispatchThreadID) {
    int3 c = cellOf(id);
    float4 v = tVel[id];
    if (v.w < 0.5) {
        float o = tPress[id];
        v.xyz -= float3(pressAt(c + int3(1, 0, 0), o) - pressAt(c - int3(1, 0, 0), o), pressAt(c + int3(0, 1, 0), o) - pressAt(c - int3(0, 1, 0), o),
                        pressAt(c + int3(0, 0, 1), o) - pressAt(c - int3(0, 0, 1), o)) / (2 * FC);
    }
    u3x4[id] = v;
}

// ---------------------------------------------------------------------------------------------- the smoke by the car
[numthreads(8, 8, 8)]
void Guess(uint3 id : SV_DispatchThreadID) {
    float4 v = tVel[id];
    if (Reset != 0 || v.w > 0.5) { u3x4[id] = 0; return; }
    float3 back = middle(cellOf(id)) - v.xyz * Dt;
    float share = fineShare(back, OrgBefore);
    float4 g = share < 1 ? float4(wideAt(back, WideBefore).x, 0, 0, dustWas(back)) : 0;
    u3x4[id] = share > 0 ? lerp(g, gasAt(back), share) : g;
}
[numthreads(8, 8, 8)]
void Carry(uint3 id : SV_DispatchThreadID) {
    int3 c = cellOf(id);
    float3 p = middle(c);
    float4 v = tVel[id];
    if (v.w > 0.5) { u3x4[id] = 0; return; }
    float4 g = 0;
    if (Reset == 0) {
        g = tGuess[id];
        float3 back = p - v.xyz * Dt, on = p + v.xyz * Dt;
        float share = fineShare(back, OrgBefore);
        if (share > 0 && holds(p, OrgBefore) && holds(on, Org)) {           // the guess, less half the error of going there and back
            float4 m = g + 0.5 * (gasAt(p) - tGuess.SampleLevel(Wrap, on / FS, 0)), lo = 1e8, hi = 0;
            int3 b = int3(floor(back / FC - 0.5));
            [unroll] for (int i = 0; i < 8; i++) {
                float4 q = tGas[slot(b + int3(i & 1, (i >> 1) & 1, i >> 2))];
                lo = min(lo, q);
                hi = max(hi, q);
            }
            g = lerp(g, clamp(m, lo, hi), share);
        }
    }
    float h = above(p);
    g.x = thinner(g.x, h);
    g.yw *= exp(-Dt * float2((1 + h * 0.8) / 2.0, 0.693 / max(DustHalf, 0.4)));
    float grown = g.z * (1 - exp(-Dt / 0.40));                              // young smoke turns white and thick in a moment
    g.x += grown;
    g.z -= grown;
    [unroll] for (int k = 0; k < 4; k++) {
        float e = Wheel[k].w;
        if (e <= 0.001) continue;
        // along the way the tyre came since the last frame, so that fast slides leave a line and not dots
        float3 a = WheelBefore[k].xyz, ab = Wheel[k].xyz - a;
        if (any(p < min(a, a + ab) - 0.6) || any(p > max(a, a + ab) + 0.7)) continue;
        float s = 0;
        [unroll] for (int i = 0; i < 8; i++) {
            float3 q = p + (float3(i & 1, (i >> 1) & 1, i >> 2) - 0.5) * FC * 0.5;
            float3 r = q - (a + ab * saturate(dot(q - a, ab) / max(dot(ab, ab), 1e-5))) - float3(0, 0, 0.09);
            float side = dot(r, CarRight), along = dot(r, CarFwd);
            s += exp(-side * side / 0.020 - along * along / 0.040 - r.z * r.z / 0.020);
        }
        s *= 0.125 * e * Dt / (1 + 1.1 * length(ab));
        s *= 0.8 + 0.4 * tNoise.SampleLevel(Wrap, float3(Time * 0.11, k * 0.27, 0.5), 0).x;     // never quite even
        g.xyz += float3(0.8, 5.0, 140) * s;
    }
    if (Dusty > 0.5) {
        float fast = min(length(CarVel), 25);
        [loop] for (int j = 0; j < 4; j++) {
            float e = Dirt[j].x;
            if (e <= 0.01) continue;
            float3 off = float3(0, 0, 0.10) - CarFwd * 0.22, a = WheelBefore[j].xyz + off, ab = Wheel[j].xyz + off - a;
            if (any(p < min(a, a + ab) - 1) || any(p > max(a, a + ab) + 1)) continue;
            float3 r = p - (a + ab * saturate(dot(p - a, ab) / max(dot(ab, ab), 1e-5)));
            float side = dot(r, CarRight), along = dot(r, CarFwd);
            float s = exp(-side * side / 0.060 - along * along / 0.11 - r.z * r.z / 0.055);
            if (s < 0.003) continue;
            // ground is never even: clumps, bumps and dry patches give puffs
            float n = grain(p * 3.1 + float3(0, 0, Time * 6) + j * 5.7).x, patch0 = grain(float3(Wheel[j].xy * 0.55, j * 3.1)).x;
            g.w += s * e * Dt * lerp(5, 14, fast / 25) * (0.25 + 1.5 * smoothstep(0.28, 0.72, n)) * (0.45 + 1.1 * patch0);
        }
    } else g.w = 0;
    g *= thinned(p, FC);
    u3x4[id] = clamp(g, 0, float4(4, 2, 9, 4));
}

// ---------------------------------------------------------------------------------------------- the trail
[numthreads(8, 8, 8)]
void Trail(uint3 id : SV_DispatchThreadID) {
    int3 c = wideCellOf(id);
    float3 p = (float3(c) + 0.5) * WC;
    if (any(p < BoxLo - 2) || any(p > BoxHi + 2) || height(p) < -WC * 3) { u3x4[id] = 0; uDust[id] = 0; return; }
    float4 f = 0;
    float du = 0;
    if (Reset == 0) {
        float3 v = wideAt(p, WideBefore).yzw;
        f = wideAt(p - v * Dt, WideBefore);
        du = dustWas(p - v * Dt) * exp(-Dt * 0.693 / max(DustHalf * 1.2, 0.4));
        float h = above(p);
        f.x = thinner(f.x, h);
        f.yzw *= exp(-Dt * 0.45);
        if (f.x + du > 0.0005) {
            float3 e = noise(p * 0.017 + float3(0.006, -0.005, -0.010) * Time) * 6.0 + noise(p * 0.043 + float3(-0.011, 0.009, -0.014) * Time) * 6.5;
            e += noise(p * 0.0062 + float3(-0.002, 0.003, -0.004) * Time) * 10.0;
            // hot smoke spreads: from where it is thick to where it is thin
            const float o = WC * 1.5;
            float3 thinner = float3(wideAt(p - float3(o, 0, 0), WideBefore).x - wideAt(p + float3(o, 0, 0), WideBefore).x,
                                 wideAt(p - float3(0, o, 0), WideBefore).x - wideAt(p + float3(0, o, 0), WideBefore).x,
                                 (wideAt(p - float3(0, 0, o), WideBefore).x - wideAt(p + float3(0, 0, o), WideBefore).x) * 0.6);
            e += thinner / (length(thinner) + 0.05) * 2.6;
            f.yzw += (e * lerp(0.8, 1.3, h) + float3(0, 0, 0.42 * lerp(1, 0.3, h))) * Dt;
            f.yzw = pushed(p, f.yzw, WC * 0.5);
            float thin = thinned(p, WC) * (otherAt(p) >= 0 ? exp(-Dt * 8) : 1);
            f.x *= thin;
            du *= thin;
        }
        int3 rim = min(c - Wide, Wide + WN - 1 - c);                        // no hard edge where the grid ends
        float inside = 1 - saturate(Dt * 3 * (1 - saturate((min(rim.x, rim.y) - 1) / 14.0)));
        f.x *= inside;
        du *= inside;
    }
    float share = fineShare(p, Org);
    if (share > 0) {
        float4 g = 0;
        float dn = 0;
        [unroll] for (int i = 0; i < 8; i++) {
            float3 q = p + (float3(i & 1, (i >> 1) & 1, i >> 2) - 0.5) * 0.19;
            float4 a = gasAt(q);
            float3 v = tVel.SampleLevel(Wrap, q / FS, 0).xyz;
            float d = a.x + a.z * 0.5;
            g += float4(d, v * (d + a.w + 0.01));
            dn += a.w;
        }
        g.yzw /= g.x + dn + 0.08;
        g.yzw *= min(1, 5 / max(length(g.yzw), 1e-3));
        f = lerp(f, float4(g.x / 8, g.yzw), share);
        du = lerp(du, dn / 8, share);
    }
    f.yzw *= min(1, 7 / max(length(f.yzw), 1e-3));
    u3x4[id] = f.x + du < 0.0002 ? 0 : f;
    uDust[id] = du;
}

// Which blocks of 8 x 8 x 8 cells hold any smoke, so that drawing skips the empty ones. One blended reading at a corner
// covers eight cells.
[numthreads(4, 4, 4)]
void FineBricks(uint3 id : SV_DispatchThreadID) {
    float m = 0;
    [loop] for (int z = 0; z <= 4 && m < 0.003; z++) [loop] for (int y = 0; y <= 4; y++) [loop] for (int x = 0; x <= 4; x++) {
        float4 g = tGas.SampleLevel(Wrap, (float3(id * 8) + float3(x, y, z) * 2) / float3(FN), 0);
        m = max(m, g.x + g.z * 0.05 + g.w);
    }
    u3x1[id] = m > 0.003 ? 1 : 0;
}
[numthreads(4, 4, 4)]
void WideBricks(uint3 id : SV_DispatchThreadID) {
    float m = 0;
    [loop] for (int z = 0; z <= 4 && m < 0.003; z++) [loop] for (int y = 0; y <= 4; y++) [loop] for (int x = 0; x <= 4; x++)
    {
        float3 at = (float3(id * 8) + float3(x, y, z) * 2) / float3(WN);
        m = max(m, tWide.SampleLevel(Wrap, at, 0).x);
        if (Dusty > 0.5) m = max(m, tDust.SampleLevel(Wrap, at, 0));
    }
    u3x1[id] = m > 0.003 ? 1 : 0;
}

uint scramble(uint x) { x ^= x >> 16; x *= 0x7feb352dU; x ^= x >> 15; x *= 0x846ca68bU; return x ^ (x >> 16); }
[numthreads(4, 4, 4)]
void Noise(uint3 id : SV_DispatchThreadID) {
    uint h = scramble(id.x + 64 * id.y + 4096 * id.z + 1);
    float4 r;
    [unroll] for (int i = 0; i < 4; i++) { h = scramble(h + 0x9e3779b9U); r[i] = (h >> 8) / 16777215.0; }
    u3x4[id] = r;
}

// ---------------------------------------------------------------------------------------------- how thick, how bright
float body(float b) { return 1 - exp(-b * 2.1); }                           // never a wall
float smokeAt(float3 p) {
    float share = fineShare(p, Org), s = 0;
    if (share < 1) s = wideAt(p, Wide).x + (Dusty > 0.5 ? dustFar(p, Wide) * DustThick : 0);
    if (share > 0) { float4 g = gasAt(p); s = lerp(s, g.x + g.z * 0.05 + g.w * DustThick, share); }
    return s;
}
// How much light comes through the smoke to each half-size cell of the fine grid.
[numthreads(8, 8, 8)]
void Light(uint3 id : SV_DispatchThreadID) {
    int3 half0 = Org >> 1, n = FN >> 1;
    float3 p = (float3(half0 + ((int3(id) - half0) & (n - 1))) + 0.5) * FC * 2;
    float s = 0;
    [loop] for (int j = 1; j <= 6; j++) {
        float c = body(smokeAt(p + LightDir * (j * 0.3 - 0.1)));
        s += c * (0.6 + 0.4 * c) * 0.3;
    }
    u3x1[id] = exp(-s * 2.0);
}
float lightAt(float3 p) {
    float share = fineShare(p, Org), l = 1;
    if (share < 1) {
        float a = body(smokeAt(p + LightDir * 0.7)), b = body(smokeAt(p + LightDir * 1.7));
        l = exp(-(a * (0.6 + 0.4 * a) * 0.9 + b * (0.6 + 0.4 * b) * 1.1) * 2.0);
    }
    return share > 0 ? lerp(l, tLight.SampleLevel(Wrap, p / FS, 0), share) : l;
}

float distanceAt(float2 uv) {
    int2 p = clamp(int2(uv * Render), 0, int2(Render) - 1);
    float d = tDepth.Load(int3(p, 0)) + DepthA;
    return abs(d) < 1e-9 ? 1e6 : clamp(DepthB / d, 0, 1e6);                 // along the view, not along the ray
}
float3 rayAt(float2 uv) {                                                   // one metre along the view
    return CamFwd + CamRight * ((uv.x * 2 - 1) * TanX) + CamUp * ((1 - uv.y * 2) * TanY);
}
// How bright the scene is around the car, from the picture itself: the smoke is lit with that, day or night.
[numthreads(1, 1, 1)]
void Ambient(uint3 id : SV_DispatchThreadID) {
    float3 sum = 0;
    float weight = 0, found = 0;
    float3 soil = 0;
    float3 at = HasCar > 0.5 ? CarAt : (BoxLo + BoxHi) * 0.5;
    [loop] for (int y = 0; y < 18; y++) [loop] for (int x = 0; x < 32; x++) {
        float2 uv = (float2(x, y) + 0.5) / float2(32, 18);
        float z = distanceAt(uv);
        if (z > 300) continue;
        float3 c = tScene.Load(int3(int2(uv * Render), 0)).rgb;
        if (!all(isfinite(c))) continue;
        float3 there = CamAt + rayAt(uv) * z, d = there - at;
        if (Dusty > 0.5 && abs(height(there)) < 0.45 && dot(d, d) < 140 && (abs(dot(d, CarRight)) > HalfW + 0.25 || abs(dot(d, CarFwd)) > HalfL + 0.25)) {
            soil += log(max(c, 1e-4));
            found++;
        }
        float w = 0.01 + exp(-dot(d, d) / 500);
        sum += log(max(c, 1e-5)) * w;
        weight += w;
    }
    float4 was = tAmbient[uint2(0, 0)];
    float3 now = weight > 0 ? exp(sum / weight) : was.rgb;
    now = lerp(dot(now, float3(0.2126, 0.7152, 0.0722)).xxx, now, 0.25);    // smoke is grey, not the road's colour
    u2x4[id.xy] = float4(was.a > 0.5 ? lerp(now, was.rgb, AmbientKeep) : now, 1);
    // The ground around the car: its colour, and in w how bright it is in the picture (0: not seen yet).
    float4 old = tAmbient[uint2(1, 0)];
    if (found > 4) {
        float3 c = exp(soil / found);
        float l = max(dot(c, float3(0.2126, 0.7152, 0.0722)), 1e-5);
        float4 seen = float4(clamp(c / l, 0.35, 1.9), l);
        old = old.a > 0 ? lerp(seen, old, lerp(1, AmbientKeep, 0.5)) : seen;
    }
    u2x4[uint2(1, 0)] = old;
}

// ---------------------------------------------------------------------------------------------- the picture
float strand(float x) { return 1 - abs(2 * x - 1); }
// Curls of four sizes, each bent by the one above it. `size`: what one pixel covers there; what is finer is left out.
float curls(float3 p, float size) {
    float4 a = grain(p * float3(0.65, 0.65, 0.82));
    float3 k = a.yzw - 0.5;
    float4 b = grain(p * 1.63 + k * 1.9);
    k += (b.yzw - 0.5) * 0.5;
    float n = a.x * 0.34 + b.x * 0.30 + 0.18;
    float f1 = 1 - smoothstep(0.10, 0.30, size), f2 = 1 - smoothstep(0.05, 0.13, size);
    if (f1 > 0.01) {
        float4 q = grain(p * 3.9 + k * 2.6);
        n += (lerp(q.x, strand(q.y), 0.45) - 0.5) * 0.52 * f1;
        k += (q.yzw - 0.5) * 0.35;
        if (f2 > 0.01) n += (strand(grain(p * 9.0 + k * 3.4).x) - 0.5) * 0.30 * f2;
    }
    return n;
}
// The grids' smoke with its fine shape. The shape moves with the air: two copies of it, each carried along for a
// second and then started over while the other one shows.
float shaped(float3 p, float size, float share, out float fold, out float dust) {
    fold = 1;
    dust = 0;
    float s = 0;
    float3 v = 0;
    if (share < 1) { float4 w = wideAt(p, Wide); s = w.x; v = w.yzw; if (Dusty > 0.5) dust = dustFar(p, Wide); }
    if (share > 0) {
        float4 g = gasAt(p);
        s = lerp(s, g.x + g.z * 0.05, share);
        dust = lerp(dust, g.w, share);
        v = lerp(v, tVel.SampleLevel(Wrap, p / FS, 0).xyz, share);
    }
    dust *= DustThick;
    s += dust;
    dust = saturate(dust / max(s, 1e-5));                                   // from here on: its share
    s = max(0, s - 0.0015);
    if (s <= 0) return 0;
    v *= min(1, 5 / max(length(v), 1e-3));
    float t = Time / 1.1, a = frac(t), b = frac(t + 0.5), wa = 1 - abs(a * 2 - 1);
    float n = 0;
    if (wa > 0.04) n += wa * curls(p - v * (a - 0.5) * 1.1 + floor(t) * float3(3.7, 1.9, 5.3), size);
    if (wa < 0.96) n += (1 - wa) * curls(p - v * (b - 0.5) * 1.1 + floor(t + 0.5) * float3(3.7, 1.9, 5.3) + float3(11.3, 7.1, 2.9), size);
    n = (n - 0.5) / max(0.45, sqrt(wa * wa + (1 - wa) * (1 - wa))) * 0.80 + 0.5;    // as crisp while the two mix
    float d = body(s), cut = lerp(0.36, 0.25, smoothstep(0, 0.45, d)) + above(p) * 0.05;
    float m = saturate((n - cut) / 0.30);
    m = m * m * (3 - 2 * m) * 0.65 + m * 0.35;
    fold = lerp(1, clamp(0.62 + (n - 0.5) * 2.4, 0.15, 1.15), 0.8 - 0.35 * dust);         // folds a little darker, crests light
    return d * (0.55 + 0.45 * d) * m;
}

[numthreads(8, 8, 1)]
void March(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= Low)) return;
    float2 uv = (float2(id.xy) + 0.5) / float2(Low);
    float z = distanceAt(uv);
    u2x1[id.xy] = z;
    float3 ray = rayAt(uv);
    float perView = length(ray);
    ray /= perView;
    float wall = min(z * perView, 95);
    float3 inv = 1 / select(abs(ray) < 1e-5, 1e-5, ray);
    float3 lo = max(BoxLo, float3(Wide + 1) * WC), hi = min(BoxHi, float3(Wide + WN - 1) * WC);
    float3 t0 = (lo - CamAt) * inv, t1 = (hi - CamAt) * inv;
    float3 tn = min(t0, t1), tf = max(t0, t1);
    float at = max(max(tn.x, tn.y), max(tn.z, 0.05)), end = min(min(tf.x, tf.y), min(tf.z, wall));
    float jitter = frac(52.9829189 * frac(dot(float2(id.xy) + 5.588238 * float(FrameNo % 64), float2(0.06711056, 0.00583715))));
    float3 ambient = tAmbient[uint2(0, 0)].rgb * Bright * 5.6;
    // Smoke glows a little where the light stands behind it.
    float c = dot(ray, LightDir), glow = 1 + 0.45 * saturate((0.75 / pow(max(1.25 - c, 0.05), 1.5) - 0.35));
    // Dust is made of the ground: some of the colour it has in the picture.
    float4 ground = tAmbient[uint2(1, 0)];
    float3 earth = DustTint;
    if (ground.a > 0) earth = lerp(earth, ground.rgb * dot(earth, float3(0.2126, 0.7152, 0.0722)), DustFollow);
    float3 colour = 0;
    float through = 1;
    bool first = true;
    [loop] for (int i = 0; i < 200 && at < end; i++) {
        float3 p = CamAt + ray * at;
        float share = fineShare(p, Org), block = 0;
        int3 brick;
        if (share >= 1) {
            brick = int3(floor(p / (FC * 8)));
            if (tFineBrick[(brick * 8 & (FN - 1)) / 8] < 0.5) block = FC * 8;
        } else {
            brick = int3(floor(p / (WC * 8)));
            if (tWideBrick[(brick * 8 & (WN - 1)) / 8] < 0.5) block = WC * 8;
        }
        if (block > 0) {                                                    // nothing in this block: on to the next
            float3 side = (float3(brick) + select(ray > 0, 1.0, 0.0)) * block;
            float3 to = (side - p) * inv;
            at += max(min(to.x, min(to.y, to.z)), 0) + 0.004;
            first = true;
            continue;
        }
        float size = TanY * 2 * at / float(Low.y), stride = clamp(at * 0.011, share > 0.5 ? 0.11 : 0.17, 0.5);
        if (first) { at += stride * jitter; first = false; p = CamAt + ray * at; share = fineShare(p, Org); }
        float fold, dust;
        float d = shaped(p, max(size, stride * 0.35), share, fold, dust);
        if (d > 0.0005) {
            float3 rim = min(p - lo, hi - p);                               // no cut where the drawn part of the world ends
            float clear = saturate(at / 1.2) * smoothstep(0, 1.2, min(rim.x, rim.y));      // no wall of white at the lens
            rim = min(p - float3(Wide) * WC, float3(Wide + WN) * WC - p);
            clear *= smoothstep(0, 10, min(rim.x, rim.y));                  // driving away from it: it fades, it is not cut off
            float soft = saturate((wall - at) / 0.30);                      // no hard line where it meets a surface
            float part = 1 - exp(-d * 4.4 * Thick * stride * clear * soft);
            float l = max(lightAt(p), 1e-4);
            // Light bounces a lot in pale smoke: three softer and softer helpings of it.
            float lit = (l * 0.52 * glow + pow(l, 0.38) * 0.20 + pow(l, 0.13) * 0.05) * fold;
            float sky = lerp(0.58, 1.05, saturate(height(p) / 2.2)) * lerp(1, fold, 0.5);
            colour += through * part * ambient * (float3(1.0, 0.985, 0.955) * lit + float3(0.235, 0.245, 0.262) * sky) * lerp(1, earth, dust);
            through *= 1 - part;
            if (through < 0.015) { through = 0; break; }
        }
        at += stride;
    }
    u2x4[id.xy] = float4(colour, 1 - through);
}

// The smoke over the picture. The smoke is drawn at a lower size: nine soft samples of it, and only those that lie as
// far away as the picture does there, so that it does not bleed over the car.
// Which of the bits touch this block of 8 x 8 pixels: only those are looked at for each pixel.
groupshared uint near8[128];
groupshared uint nears;
float3 withBits(float3 s, float2 uv, float z, float veil) {
    float3 ray = rayAt(uv);
    float perView = length(ray), px = 2 * TanY / float(Render.y);
    ray /= perView;
    float wall = z * perView;
    float4 ground = tAmbient[uint2(1, 0)];
    float lum = ground.a > 0 ? ground.a / max(GivesBack, 0.05) : dot(tAmbient[uint2(0, 0)].rgb, float3(0.2126, 0.7152, 0.0722)) * 4;
    [loop] for (uint k = 0; k < min(nears, 128); k++) {
        uint j = near8[k];
        float3 q = Bit[j * 2].xyz - CamAt, streak = Bit[j * 2 + 1].xyz;
        float t = dot(q, ray), r = Bit[j * 2].w, code = Bit[j * 2 + 1].w;
        if (t <= 0 || t > wall + 0.03) continue;
        float3 e = q - ray * t, across = streak - ray * dot(streak, ray);
        float wide = max(r, t * px * 0.62);
        float3 c0 = e + across * saturate(-dot(e, across) / max(dot(across, across), 1e-7));
        float d = length(c0), up = dot(c0, CamUp);
        uint what = uint(code), kind = what >> 2;
        if (r > t * px * 1.4 && kind != 3 && kind != 7) {                   // a clod has corners
            float an = atan2(up, dot(c0, CamRight));
            wide *= 0.74 + 0.17 * sin(an * 3 + j * 2.3) + 0.10 * sin(an * 5 + j * 4.1) + 0.06 * sin(an * 8 + j);
        }
        float al = (1 - smoothstep(wide * 0.55, wide, d)) * sqrt(saturate(r / wide * 1.1)) * saturate(frac(code) * 1.06) * BitTint[kind].a * veil;
        if (al > 0) s = lerp(s, BitTint[kind].rgb * (0.65 + 0.23 * (what & 3)) * lum * (0.55 + 0.75 * saturate(0.5 + 0.55 * up / wide)), al);
    }
    return s;
}
[numthreads(8, 8, 1)]
void Compose(uint3 id : SV_DispatchThreadID, uint3 group : SV_GroupID, uint inGroup : SV_GroupIndex) {
    if (inGroup == 0) nears = 0;
    GroupMemoryBarrierWithGroupSync();
    [loop] for (uint j = inGroup; j < uint(Bits); j += 64) {
        float3 q = Bit[j * 2].xyz - CamAt;
        float away = max(dot(q, CamFwd), 0.2);
        float2 at = (float2(dot(q, CamRight) / TanX, -dot(q, CamUp) / TanY) / away * 0.5 + 0.5) * float2(Render);
        float reach = (length(Bit[j * 2 + 1].xyz) + Bit[j * 2].w) / away / (2 * TanY) * float(Render.y) * 1.3 + 7;
        if (all(abs(at - (float2(group.xy) * 8 + 4)) < reach)) {
            uint n;
            InterlockedAdd(nears, 1, n);
            near8[n & 127] = j;
        }
    }
    GroupMemoryBarrierWithGroupSync();
    if (any(id.xy >= Render)) return;
    float2 uv = (float2(id.xy) + 0.5) / float2(Render);
    float z = distanceAt(uv);
    float2 g = uv * float2(Low) - 0.5;
    int2 b = int2(floor(g + 0.5));
    float off[9], least = 1e9;
    int k;
    [unroll] for (k = 0; k < 9; k++) {
        off[k] = abs(tLowZ[clamp(b + int2(k % 3 - 1, k / 3 - 1), 0, int2(Low) - 1)] - z);
        least = min(least, off[k]);
    }
    float4 sum = 0;
    float weight = 0;
    [unroll] for (k = 0; k < 9; k++) {
        int2 q = b + int2(k % 3 - 1, k / 3 - 1);
        float2 e = float2(q) - g;
        float w = exp(-dot(e, e) * 0.6 - min(40, (off[k] - least) / max(z * 0.015, 0.05)));
        sum += tLow[clamp(q, 0, int2(Low) - 1)] * w;
        weight += w;
    }
    float4 smoke = sum / max(weight, 1e-6);
    float4 c = tScene.Load(int3(id.xy, 0));
    if (Shade > 0 && z < 60) {                                              // the smoke's shadow on the road
        float3 p = CamAt + rayAt(uv) * z;
        if (abs(height(p)) < 0.35) {
            p.z += max(0.13 - height(p), 0);
            float share = fineShare(p, Org);
            if (share > 0) c.rgb *= 1 - Shade * share * (1 - tLight.SampleLevel(Wrap, p / FS, 0));
        }
    }
    float3 done = c.rgb * (1 - smoke.a) + smoke.rgb;
    if (nears > 0) done = withBits(done, uv, z, 1 - 0.5 * smoke.a);
    u2x4[id.xy] = float4(done, c.a);
}

#ifdef __spirv__
// Vulkan only. In WingVIn the picture itself takes the smoke, by a copy, and it may be kept in 32 bits a pixel. This packs the
// finished picture (bound as the scene here) the way such a picture holds it. Spare: 1 for 11, 11 and 10 bits, 2 for 9
// bits each with a shared exponent.
[[vk::image_format("r32ui")]] RWTexture2D<uint> uPacked : register(u0);
uint small(float v, uint cut, uint most) { return min((f32tof16(v) + (1u << (cut - 1))) >> cut, most); }
[numthreads(8, 8, 1)]
void Pack(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= Render)) return;
    float3 c = tScene.Load(int3(id.xy, 0)).rgb;
    c = select(isnan(c), 0, clamp(c, 0, 65000));
    if (Spare < 1.5) {
        uPacked[id.xy] = small(c.r, 4, 0x7BF) | small(c.g, 4, 0x7BF) << 11 | small(c.b, 5, 0x3DF) << 22;
        return;
    }
    float most = max(c.r, max(c.g, c.b));
    int e = max(-16, most > 0 ? int(floor(log2(most))) : -16) + 16;
    if (floor(most / exp2(float(e - 24)) + 0.5) >= 512) e++;                // rounding up may need the next exponent
    uint3 m = uint3(min(floor(c / exp2(float(e - 24)) + 0.5), 511));
    uPacked[id.xy] = m.r | m.g << 9 | m.b << 18 | uint(e) << 27;
}
#endif
