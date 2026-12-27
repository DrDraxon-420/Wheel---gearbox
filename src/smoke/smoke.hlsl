// Tyre smoke for Wheel + Gearbox: a small gas simulation on a box of air around the car, and the drawing of it.
// GPL-3.0-or-later, written for this mod. Plain compute shaders (shader model 6.0): nothing in here is tied to one
// make of graphics card.
//
// The air is a grid of 256 x 256 x 32 cells of 25 cm. A cell belongs to a fixed place in the world and is stored at
// that place modulo the grid's size, so the box can follow the car without the smoke being copied or blurred: only the
// cells that come into the box are new, and start empty.
//
// Compile with src/smoke/build-shaders.sh after a change; the mod carries the compiled result.

#define NX 256
#define NZ 32
static const int3 N = int3(NX, NX, NZ);
static const float CELL = 0.25;
static const float3 SPAN = float3(NX, NX, NZ) * CELL;

cbuffer Frame : register(b0) {
    int3 Org; float Dt;                 // the box's lowest cell, in world cells
    int3 OrgBefore; float Time;
    float3 CarAt; float HalfW;          // the body's middle and half sizes
    float3 CarRight; float HalfL;
    float3 CarFwd; float HalfH;
    float3 CarUp; float Ground;
    float3 CarVel; float YawRate;
    float4 Wheel[4];                    // where the tyre meets the road; how much it smokes (0..1)
    float4 WheelBefore[4];              // the same place a frame ago; the wheel's radius
    float4 Throw[4];                    // the speed the tyre throws its smoke at
    float3 CamAt; float TanX;
    float3 CamRight; float TanY;
    float3 CamUp; float DepthA;         // distance = DepthB / (depth + DepthA)
    float3 CamFwd; float DepthB;
    uint2 Render; uint2 Low;
    float3 BoxLo; float Thick;          // the part of the world that can hold smoke now
    float3 BoxHi; float Bright;
    uint FrameNo; uint Reset; float AmbientKeep; float HasCar;
};

Texture3D<float4> tVel : register(t0);
Texture3D<float4> tVelNew : register(t1);
Texture3D<float2> tGas : register(t2);      // smoke, heat
Texture3D<float> tPress : register(t3);
Texture3D<float> tDiv : register(t4);
Texture3D<float> tBrick : register(t5);
Texture3D<float4> tNoise : register(t6);
Texture2D<float4> tAmbient : register(t7);
Texture2D<float4> tLow : register(t8);
Texture2D<float> tLowZ : register(t9);
Texture2D<float4> tScene : register(t10);
Texture2D<float> tDepth : register(t11);
RWTexture3D<float4> u3x4 : register(u0);
RWTexture3D<float2> u3x2 : register(u0);
RWTexture3D<float> u3x1 : register(u0);
RWTexture2D<float4> u2x4 : register(u0);
RWTexture2D<float> u2x1 : register(u1);
SamplerState Wrap : register(s0);           // linear, repeating: what makes the wrapped grid read as one piece

// ---------------------------------------------------------------------------------------------- the grid
int3 slot(int3 c) { return c & (N - 1); }
int3 cellOf(uint3 id) { return Org + ((int3(id) - Org) & (N - 1)); }    // the world cell stored at `id`
float3 middle(int3 c) { return (float3(c) + 0.5) * CELL; }
bool inBox(int3 c, int3 org) { int3 d = c - org; return all(d >= 0) && all(d < N); }
// Whether a point, with the cells blended around it, was in the box a frame ago.
bool heldBefore(float3 p) {
    float3 d = p / CELL - float3(OrgBefore);
    return Reset == 0 && all(d >= 0.5) && all(d <= float3(N) - 0.5);
}
float3 carSpeed(float3 p) { return CarVel + cross(float3(0, 0, YawRate), p - CarAt); }
// Distance outside the body's box (0 inside). The underside is open: the tyres' smoke starts there.
float bodyGap(float3 p) {
    if (HasCar < 0.5) return 1e3;
    float3 r = p - CarAt;
    float3 q = abs(float3(dot(r, CarRight), dot(r, CarFwd), dot(r, CarUp))) - float3(HalfW, HalfL, HalfH);
    return length(max(q, 0));
}

// ---------------------------------------------------------------------------------------------- the air
[numthreads(8, 8, 8)]
void Advect(uint3 id : SV_DispatchThreadID) {
    int3 c = cellOf(id);
    float3 p = middle(c), v = 0;
    float2 gas = 0;
    if (Reset == 0 && inBox(c, OrgBefore)) {
        float3 back = p - tVel[id].xyz * Dt;
        if (heldBefore(back)) v = tVel.SampleLevel(Wrap, back / SPAN, 0).xyz;
        gas = tGas[id];
    }
    v *= exp(-Dt * 0.55);                                                   // the air's own drag
    v.z += Dt * (gas.y * 2.6 - gas.x * 0.12);                               // warm smoke rises, thick smoke hangs
    if (gas.x > 0.002) {                                                    // eddies, only where there is smoke
        float h = saturate((p.z - Ground) / 2.5);
        float3 a = tNoise.SampleLevel(Wrap, p * 0.021 + float3(0.013, -0.009, -0.021) * Time, 0).xyz - 0.5;
        float3 b = tNoise.SampleLevel(Wrap, p * 0.057 + float3(-0.02, 0.017, -0.034) * Time, 0).xyz - 0.5;
        v += (a * 5.0 + b * 4.0) * lerp(0.6, 1.5, h) * Dt * saturate(gas.x * 6);
    }
    float gap = bodyGap(p);
    if (gap < 1.2) {                                                        // the body pushes and drags air along
        float3 w = carSpeed(p);
        v = gap <= 0 ? w : lerp(v, w, 0.75 * exp(-gap * gap * 7) * (1 - exp(-Dt * 9)));
    }
    [unroll] for (int k = 0; k < 4; k++) {
        if (Wheel[k].w <= 0.001) continue;
        float3 r = p - Wheel[k].xyz - float3(0, 0, 0.15);
        float g = exp(-dot(r, r) / 0.20) * Wheel[k].w;
        v = lerp(v, Throw[k].xyz, g * (1 - exp(-Dt * 22)));
    }
    if (p.z < Ground + CELL * 0.5) v.z = max(v.z, 0);
    float s = length(v);
    u3x4[id] = float4(v * min(1, 45 / max(s, 1e-3)), 0);
}

float3 velNew(int3 c, float3 here) { return inBox(c, Org) ? tVelNew[slot(c)].xyz : here; }
[numthreads(8, 8, 8)]
void Diverge(uint3 id : SV_DispatchThreadID) {
    int3 c = cellOf(id);
    float3 v = tVelNew[id].xyz;
    float d = velNew(c + int3(1, 0, 0), v).x - velNew(c - int3(1, 0, 0), v).x
            + velNew(c + int3(0, 1, 0), v).y - velNew(c - int3(0, 1, 0), v).y
            + velNew(c + int3(0, 0, 1), v).z - velNew(c - int3(0, 0, 1), v).z;
    u3x1[id] = d / (2 * CELL);
}

[numthreads(8, 8, 8)]
void Clear(uint3 id : SV_DispatchThreadID) { u3x1[id] = 0; }

// Pressure: open air is 0 outside the box; the ground gives the cell's own back (nothing flows through it).
float press(int3 c, float here) {
    if ((float(c.z) + 0.5) * CELL < Ground - CELL) return here;
    return inBox(c, Org) ? tPress[slot(c)] : 0;
}
[numthreads(8, 8, 8)]
void Jacobi(uint3 id : SV_DispatchThreadID) {
    int3 c = cellOf(id);
    float o = tPress[id];
    float s = press(c + int3(1, 0, 0), o) + press(c - int3(1, 0, 0), o) + press(c + int3(0, 1, 0), o)
            + press(c - int3(0, 1, 0), o) + press(c + int3(0, 0, 1), o) + press(c - int3(0, 0, 1), o);
    u3x1[id] = (s - tDiv[id] * CELL * CELL) / 6;
}
[numthreads(8, 8, 8)]
void Project(uint3 id : SV_DispatchThreadID) {
    int3 c = cellOf(id);
    float o = tPress[id];
    float3 g = float3(press(c + int3(1, 0, 0), o) - press(c - int3(1, 0, 0), o),
                      press(c + int3(0, 1, 0), o) - press(c - int3(0, 1, 0), o),
                      press(c + int3(0, 0, 1), o) - press(c - int3(0, 0, 1), o)) / (2 * CELL);
    u3x4[id] = float4(tVelNew[id].xyz - g, 0);
}

// ---------------------------------------------------------------------------------------------- the smoke
[numthreads(8, 8, 8)]
void Carry(uint3 id : SV_DispatchThreadID) {
    int3 c = cellOf(id);
    float3 p = middle(c);
    float2 g = 0;
    float3 back = p - tVel[id].xyz * Dt;
    if (heldBefore(back)) g = tGas.SampleLevel(Wrap, back / SPAN, 0);
    float h = saturate((p.z - Ground - 0.6) / 3.0);
    g.x *= exp(-Dt * lerp(0.10, 0.30, h));                                  // thins out, faster higher up
    g.x = max(0, g.x - Dt * 0.003);
    g.y *= exp(-Dt * 0.8);
    [unroll] for (int k = 0; k < 4; k++) {
        float e = Wheel[k].w;
        if (e <= 0.001) continue;
        // along the way the tyre came since the last frame, so that fast slides leave a line and not dots
        float3 a = WheelBefore[k].xyz, ab = Wheel[k].xyz - a;
        float3 r = p - (a + ab * saturate(dot(p - a, ab) / max(dot(ab, ab), 1e-5))) - float3(0, 0, 0.12);
        float s = exp(-dot(r, r) / 0.085) * e * Dt;
        g += float2(26.0, 9.0) * s;
    }
    if (p.z < Ground - CELL || bodyGap(p) <= 0) g = 0;
    int3 rim = min(c - Org, Org + N - 1 - c);                               // no hard edge where the box ends
    g.x *= 1 - Dt * 3 * (1 - saturate((min(rim.x, rim.y) - 1) / 14.0));
    u3x2[id] = min(g, float2(2.5, 1.5));
}

// Which blocks of 8 x 8 x 8 cells hold any smoke, so that drawing skips the empty ones.
[numthreads(4, 4, 4)]
void Bricks(uint3 id : SV_DispatchThreadID) {
    float m = 0;
    for (int z = -1; z <= 8; z++) for (int y = -1; y <= 8; y++) for (int x = -1; x <= 8; x++)
        m = max(m, tGas[slot(int3(id) * 8 + int3(x, y, z))].x);
    u3x1[id] = m > 0.004 ? 1 : 0;
}

uint scramble(uint x) { x ^= x >> 16; x *= 0x7feb352dU; x ^= x >> 15; x *= 0x846ca68bU; return x ^ (x >> 16); }
[numthreads(4, 4, 4)]
void Noise(uint3 id : SV_DispatchThreadID) {
    uint h = scramble(id.x + 64 * id.y + 4096 * id.z + 1);
    float4 r;
    [unroll] for (int i = 0; i < 4; i++) { h = scramble(h + 0x9e3779b9U); r[i] = (h >> 8) / 16777215.0; }
    u3x4[id] = r;
}

// ---------------------------------------------------------------------------------------------- the picture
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
    float weight = 0;
    float3 at = HasCar > 0.5 ? CarAt : (BoxLo + BoxHi) * 0.5;
    [loop] for (int y = 0; y < 27; y++) [loop] for (int x = 0; x < 48; x++) {
        float2 uv = (float2(x, y) + 0.5) / float2(48, 27);
        float z = distanceAt(uv);
        if (z > 300) continue;
        float3 c = tScene.Load(int3(int2(uv * Render), 0)).rgb;
        if (!all(isfinite(c))) continue;
        float3 d = CamAt + rayAt(uv) * z - at;
        float w = 0.01 + exp(-dot(d, d) / 500);
        sum += log(max(c, 1e-5)) * w;
        weight += w;
    }
    float4 was = tAmbient[uint2(0, 0)];
    float3 now = weight > 0 ? exp(sum / weight) : was.rgb;
    now = lerp(dot(now, float3(0.2126, 0.7152, 0.0722)).xxx, now, 0.25);    // smoke is grey, not the road's colour
    u2x4[id.xy] = float4(was.a > 0.5 ? lerp(now, was.rgb, AmbientKeep) : now, 1);
}

float smokeAt(float3 p) { return tGas.SampleLevel(Wrap, p / SPAN, 0).x; }
float curls(float3 p, float size) {
    float4 a = tNoise.SampleLevel(Wrap, p * 0.0165, 0);
    float3 q = p + (a.yzw - 0.5) * 1.1;
    float n = a.x * 0.42 + tNoise.SampleLevel(Wrap, q * 0.041, 0).y * 0.32;
    n += size < 0.30 ? tNoise.SampleLevel(Wrap, q * 0.098, 0).z * 0.17 : 0.085;
    n += size < 0.10 ? tNoise.SampleLevel(Wrap, q * 0.23, 0).w * 0.09 : 0.045;
    return n;
}
// The grid's smoke with its fine shape. The shape moves with the air: two copies of it, each carried along for a
// second and a half and then started over while the other one shows.
float shaped(float3 p, float size, out float rim) {
    rim = 1;
    float g = smokeAt(p);
    if (g < 0.004) return 0;
    float3 v = tVel.SampleLevel(Wrap, p / SPAN, 0).xyz;
    v *= min(1, 4 / max(length(v), 1e-3));
    float t = Time / 1.5, a = frac(t), b = frac(t + 0.5), wa = 1 - abs(a * 2 - 1);
    float n = curls(p - v * (a - 0.5) * 1.5 + floor(t) * 3.7, size) * wa
            + curls(p - v * (b - 0.5) * 1.5 + floor(t + 0.5) * 3.7 + 17.3, size) * (1 - wa);
    float body = 1 - exp(-g * 2.4);
    float cut = lerp(0.47, 0.24, body);
    float s = smoothstep(cut, cut + 0.24, n);
    rim = 0.72 + 0.42 * smoothstep(cut, cut + 0.36, n);
    return body * s * (0.35 + 0.65 * body);
}
float lightAt(float3 p) {
    const float3 L = normalize(float3(0.35, 0.25, 0.9));
    float s = smokeAt(p + L * 0.35) * 0.5 + smokeAt(p + L * 0.95) * 0.8 + smokeAt(p + L * 1.9) * 1.1;
    return exp(-s * 1.05);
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
    float3 lo = max(BoxLo, float3(Org) * CELL + CELL), hi = min(BoxHi, float3(Org + N) * CELL - CELL);
    float3 t0 = (lo - CamAt) * inv, t1 = (hi - CamAt) * inv;
    float3 tn = min(t0, t1), tf = max(t0, t1);
    float at = max(max(tn.x, tn.y), max(tn.z, 0.05)), end = min(min(tf.x, tf.y), min(tf.z, wall));
    float jitter = frac(52.9829189 * frac(dot(float2(id.xy) + 5.588238 * float(FrameNo % 64), float2(0.06711056, 0.00583715))));
    float3 ambient = tAmbient[uint2(0, 0)].rgb * Bright * 5.0;
    float3 colour = 0;
    float through = 1;
    bool first = true;
    [loop] for (int i = 0; i < 220 && at < end; i++) {
        float3 p = CamAt + ray * at;
        int3 brick = int3(floor(p / (CELL * 8)));
        if (tBrick[(brick * 8 & (N - 1)) / 8] < 0.5) {                      // nothing in this block: on to the next
            float3 side = (float3(brick) + select(ray > 0, 1.0, 0.0)) * CELL * 8;
            float3 to = (side - p) * inv;
            at += max(min(to.x, min(to.y, to.z)), 0) + 0.004;
            first = true;
            continue;
        }
        float size = TanY * 2 * at / float(Low.y), stride = clamp(at * 0.013, 0.11, 0.55);
        if (first) { at += stride * jitter; first = false; p = CamAt + ray * at; }
        float rim;
        float d = shaped(p, max(size, stride * 0.5), rim);
        if (d > 0.0005) {
            float near = saturate(at / 1.2);                                // no wall of white at the lens
            float soft = saturate((wall - at) / 0.35);                      // no hard line where it meets a surface
            float part = 1 - exp(-d * 5.0 * Thick * stride * near * soft);
            float l = lightAt(p);
            float sky = 0.55 + 0.25 * saturate((p.z - Ground) / 2);
            colour += through * part * ambient * (sky * float3(0.94, 0.97, 1.0) + l * 0.75 * float3(1.0, 0.985, 0.95)) * rim;
            through *= 1 - part;
            if (through < 0.015) { through = 0; break; }
        }
        at += stride;
    }
    u2x4[id.xy] = float4(colour, 1 - through);
}

// The smoke over the picture. The smoke is drawn at a lower size; at the edge of a nearer thing only the samples that
// lie at the same distance count, so it does not bleed over the car.
[numthreads(8, 8, 1)]
void Compose(uint3 id : SV_DispatchThreadID) {
    if (any(id.xy >= Render)) return;
    float2 uv = (float2(id.xy) + 0.5) / float2(Render);
    float z = distanceAt(uv);
    float2 q = uv * float2(Low) - 0.5;
    int2 b = int2(floor(q));
    float2 f = q - b;
    float4 sum = 0;
    float weight = 0;
    [unroll] for (int i = 0; i < 4; i++) {
        int2 o = int2(i & 1, i >> 1), s = clamp(b + o, 0, int2(Low) - 1);
        float w = (o.x ? f.x : 1 - f.x) * (o.y ? f.y : 1 - f.y) + 0.001;
        w /= 0.02 + abs(tLowZ[s] - z) / max(z, 0.1);
        sum += tLow[s] * w;
        weight += w;
    }
    float4 smoke = sum / weight;
    float4 c = tScene.Load(int3(id.xy, 0));
    u2x4[id.xy] = float4(c.rgb * (1 - smoke.a) + smoke.rgb, c.a);
}
