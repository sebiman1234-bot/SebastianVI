// The reflections' stand-in (ported from ReVIctory-RDNA3, GPL-3.0-or-later; ReVIctory by
// ReTerryDavis, ReVictory-RDNA3 by VGLALALA). One source, one root signature, each pass chosen by
// a definition (see `ambient.rs`, REFLECT_SOURCE). Tables: t0 depth, t1 raw diffuse light, t2 the
// title's sky probe cube, u0 the image the title wrote; root views: cells, points (the
// estimate's, shared with ambient.rs), stats, sky.
#define RS "RootConstants(num32BitConstants=15, b0), DescriptorTable(SRV(t0, flags=DESCRIPTORS_VOLATILE)), DescriptorTable(SRV(t1, flags=DESCRIPTORS_VOLATILE)), DescriptorTable(UAV(u0)), UAV(u1), UAV(u2), UAV(u3), UAV(u4), DescriptorTable(SRV(t2, flags=DESCRIPTORS_VOLATILE)), UAV(u5), StaticSampler(s0, filter = FILTER_MIN_MAG_MIP_LINEAR)"
#define CX 64
#define CY 36
#define CELLS (CX * CY)
#define PX 160
#define PY 90
#define BANDS 8
#define LOCAL_RAW (PX * PY + BANDS)
#define LOCAL_AT  (LOCAL_RAW + PX * PY)
#define TALLY 64
#define BINS 32
#define TITLE_AT 192
#define OUT_FROM 0.1
#define OUT_TO 0.25
#define PROBE_AT 208
#define PROBE_N 256
#define LIT_FROM 0.02
#define LIT_TO 0.06
cbuffer Set : register(b0) {
    float level; float constant; float strength; float radius;
    float near; float tan_y; uint width; uint height;
    float follow; float most; float air; uint probe;
    float jump; float fresh; float dt;
};
Texture2D<float> depth : register(t0);
RWStructuredBuffer<float4> cells : register(u1);
RWStructuredBuffer<float4> points : register(u2);
RWByteAddressBuffer stats : register(u3);
RWStructuredBuffer<float4> sky : register(u4);
// The off-screen local lights gathered (LIGHTS): at 76 their count, from EXTRA_LIGHTS 32 bytes of view-space
// position and radius, colour and 1/r^2 each.
RWByteAddressBuffer extra : register(u5);
#define EXTRA_LIGHTS 128
#define MAX_LIGHTS 32
bool ok1(float v) { return !(isnan(v) || isinf(v)); }
bool ok3(float3 v) { return !(any(isnan(v)) || any(isinf(v))); }

static const float3 LUMA = float3(0.2126, 0.7152, 0.0722);

// Effective brightness that matches `LUMA` for neutral and warm colors
// (`0.65 * max <= LUMA`) while not under-counting saturated purple/violet/blue
// twilight sky where green (71.5% of `LUMA`) is near zero.
float energy(float3 c) {
    return max(dot(c, LUMA), 0.65 * max(c.r, max(c.g, c.b)));
}

// The title's own light this frame: the median of what its resolve left on
// the surfaces seen (0 indoors, where it leaves black; out of doors the
// sky's light, whichever way the camera looks).
float title_light() {
    return asfloat(stats.Load(TITLE_AT));
}

// Out of doors, as a share: the title's own light is a fair part of the
// light the screen shows (the slow mean of the cells), not the black it
// leaves indoors.
float outdoors_of(float t) {
    float shown = max(dot(cells[CELLS].rgb, LUMA), 1e-6);
    return smoothstep(OUT_FROM, OUT_TO, t / shown);
}
float outdoors() {
    return outdoors_of(title_light());
}

// How lit this place is against the view (`jump`, DARNER_REFLECT_SHADE): the cells' light
// taken between their centres, over the slow mean. Low under stairs and eaves out of doors,
// where the title's missed rays still return the open sky's light (no rays find what is
// above). Shortcut: dark surfaces in the sun count as shade a little too; 0 turns it off.
float shade_open(int2 p, float2 size) {
    if (jump <= 0.0) return 1.0;
    float2 g = (float2(p) + 0.5) * float2(CX, CY) / size - 0.5;
    int2 g0 = int2(floor(g));
    float2 f = g - float2(g0);
    float l[4];
    for (int k = 0; k < 4; k++) {
        int2 at = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(CX - 1, CY - 1));
        l[k] = dot(cells[at.y * CX + at.x].rgb, LUMA);
    }
    float here = lerp(lerp(l[0], l[1], f.x), lerp(l[2], l[3], f.x), f.y);
    float lit = smoothstep(0.05, 0.3, here / max(dot(cells[CELLS].rgb, LUMA), 1e-6));
    return lerp(1.0, lit, saturate(jump));
}

// The title's own light is the sky's, as a share: a fair part of the light
// its sky probe gives (what every ray that misses returns, scaled), as out
// of doors, where its probes' rays that miss see the sky (0.46 at sunset,
// capture-2). Indoors its resolve leaves black, or only what its screen
// traces find of the room and its lamps: 0.0019 in the cutscene of
// capture-1 (D:), whose room counted as out of doors by `outdoors()` and
// kept the sky in its reflections (glowing blue eyes). 1 when the probe was
// not read (the test off, or no probe found in the resolve's table).
float sky_lit_of(float t) {
    float4 sky_probe = asfloat(stats.Load4(PROBE_AT));
    if (sky_probe.w <= 0.0) return 1.0;
    return smoothstep(LIT_FROM, LIT_TO, t / max(energy(sky_probe.rgb), 1e-6));
}
float sky_lit() {
    return sky_lit_of(title_light());
}

// The garbage of the probes' memory on AMD: pure hot magenta (R ~= B, G ~= 0).
// Kept narrow enough that real violet/purple twilight sky light is not flagged.
bool garbage(float3 c) {
    float lo = min(c.r, c.b);
    float hi = max(c.r, c.b);
    return c.g < 0.1 * lo && lo > 0.35 * hi && hi > 0.15;
}

// The octave of a brightness among BINS (0: black, below 2^-16).
uint octave(float l) {
    return l < exp2(-16.0) ? 0 : uint(clamp(floor(log2(l)) + 17.0, 1.0, BINS - 1.0));
}

// The brightness below which that share of what was tallied by octaves
// is, within the octave by the share below it (the lowest is black).
float quantile(uint bins[BINS], float share) {
    uint all = 0;
    for (uint i = 0; i < BINS; i++) all += bins[i];
    float middle = float(all) * share, before = 0.0;
    for (uint j = 0; j < BINS; j++) {
        float n = float(bins[j]);
        if (n > 0.0 && before + n >= middle) {
            return j == 0 ? 0.0 : exp2(float(j) - 17.0 + saturate((middle - before) / n));
        }
        before += n;
    }
    return 0.0;
}

// The point seen at a texel, in metres from the eye (x right, y up, z away).
float3 seen(int2 p, float2 size) {
    float d = depth.Load(int3(clamp(p, int2(0, 0), int2(size) - 1), 0));
    float z = min(near / max(d, 1e-7), 1000.0);
    float2 ndc = (float2(p) + 0.5) / size * 2.0 - 1.0;
    return float3(ndc.x * tan_y * size.x / size.y * z, -ndc.y * tan_y * z, z);
}

// The surface's normal at a texel, towards the eye, from the depth around;
// `c` the point seen there.
float3 normal_at(int2 p, float2 size, out float3 c) {
    c = seen(p, size);
    float3 l = seen(p + int2(-1, 0), size), r = seen(p + int2(1, 0), size);
    float3 u = seen(p + int2(0, -1), size), d = seen(p + int2(0, 1), size);
    float3 dx = abs(l.z - c.z) < abs(r.z - c.z) ? c - l : r - c;
    float3 dy = abs(u.z - c.z) < abs(d.z - c.z) ? c - u : d - c;
    float3 n = normalize(cross(dy, dx) + float3(0, 0, -1e-9));
    if (dot(n, c) > 0.0) n = -n;
    return n;
}

// A little noise of a texel's place, 0 to 1.
float noise_at(int2 p) {
    return frac(52.9829189 * frac(dot(float2(p), float2(0.06711056, 0.00583715))));
}

// The four points around a texel (of the 160x90) and their weights, those
// at its own depth `z` first; which four is dithered a little.
void around(int2 p, float2 size, float z, float noise, out uint q[4], out float w[4]) {
    float2 g = (float2(p) + 0.5) / size * float2(PX, PY) - 0.5 + (noise - 0.5) * 0.5;
    int2 g0 = int2(floor(g));
    float2 f = g - float2(g0);
    for (int k = 0; k < 4; k++) {
        int2 at = clamp(g0 + int2(k & 1, k >> 1), int2(0, 0), int2(PX, PY) - 1);
        float there = seen(int2((float2(at) + 0.5) * size / float2(PX, PY)), size).z;
        float2 b = float2(k & 1 ? f.x : 1 - f.x, k >> 1 ? f.y : 1 - f.y);
        w[k] = (b.x * b.y + 1e-3) / (0.02 + abs(there - z) / z);
        q[k] = uint(at.y * PX + at.x);
    }
}

float3 unpack(uint v) {
    return float3(v & 511, (v >> 9) & 511, (v >> 18) & 511) * exp2(float(v >> 27) - 24.0);
}
uint pack(float3 c) {
    c = clamp(c, 0.0, 65408.0);
    float top = max(c.r, max(c.g, c.b));
    int e = clamp(int(floor(log2(max(top, 1e-9)))) + 16, 0, 31);
    float scale = exp2(float(24 - e));
    if (top * scale >= 511.5) { e = min(e + 1, 31); scale = exp2(float(24 - e)); }
    uint3 m = min(uint3(c * scale + 0.5), 511u);
    return m.r | (m.g << 9) | (m.b << 18) | (uint(e) << 27);
}

#ifdef TITLE
// The title's own light: what its resolve left, tallied by octaves of
// brightness at four places around each of the 160x90 points (not the sky,
// not the garbage), in `stats` from TALLY; then its median at TITLE_AT, with
// how many places were tallied, and the tally cleared for the next frame.
RWTexture2D<uint> light : register(u0);
groupshared uint gs_tbins[BINS];
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void tally(uint3 at : SV_DispatchThreadID, uint gi : SV_GroupIndex) {
    if (gi < BINS) gs_tbins[gi] = 0u;
    GroupMemoryBarrierWithGroupSync();
    if (at.x < PX && at.y < PY) {
        float2 size = float2(width, height);
        float2 cell = size / float2(PX, PY);
        float lsum = 0.0, lmax = 0.0, zsum = 0.0;
        uint valid = 0;
        for (uint k = 0; k < 4; k++) {
            int2 p = int2((float2(at.xy) + float2(k & 1, k >> 1) * 0.5 + 0.25) * cell);
            float z = seen(p, size).z;
            if (z > 900.0) continue;
            float3 c = unpack(light[p]);
            if (garbage(c)) continue;
            float l = dot(c, LUMA);
            lsum += l;
            lmax = max(lmax, l);
            zsum += z;
            valid += 1;
            uint ignored;
            InterlockedAdd(gs_tbins[octave(l)], 1u, ignored);
        }
        // Keep a robust per-point local title light (dropping the single brightest
        // sample when 3+ are valid) for the per-place outdoors gate.
        float local_l = valid >= 3 ? (lsum - lmax) / float(valid - 1) : (valid > 0 ? lsum / float(valid) : 0.0);
        float local_z = valid > 0 ? zsum / float(valid) : 1000.0;
        sky[LOCAL_RAW + at.y * PX + at.x] = float4(local_l, float(valid), local_z, 0.0);
    }
    GroupMemoryBarrierWithGroupSync();
    if (gi < BINS) {
        uint cnt = gs_tbins[gi];
        if (cnt > 0u) {
            uint ignored;
            stats.InterlockedAdd(TALLY + 4u * gi, cnt, ignored);
        }
    }
}
[RootSignature(RS)]
[numthreads(1, 1, 1)]
void typical() {
    uint bins[BINS];
    uint all = 0;
    for (uint i = 0; i < BINS; i++) {
        bins[i] = stats.Load(TALLY + 4 * i);
        all += bins[i];
    }
    // (Fewer than 64 places: the view is sky, or nothing is known.)
    float t = all >= 64 ? quantile(bins, 0.5) : 0.0;
    stats.Store2(TITLE_AT, uint2(asuint(t), all));
    for (uint k = 0; k < BINS; k++) stats.Store(TALLY + 4 * k, 0);
}
#endif

#ifdef TALLY_RAW
// Pre-temporal diffuse tally: reads the current frame's un-temporalized diffuse
// probe radiance SRV (`RAW_LIGHT` at (1, 120) or `RAW_LIGHT_CB` at (1, 128),
// R9G9B9E5) so previous frames' `raise` output in the temporal history cannot
// contaminate `TITLE_AT` or `LOCAL_RAW` indoors.
Texture2D<float3> raw_light : register(t1);
groupshared uint gs_rbins[BINS];


[RootSignature(RS)]
[numthreads(8, 8, 1)]
void tally_raw(uint3 at : SV_DispatchThreadID, uint gi : SV_GroupIndex) {
    if (gi < BINS) gs_rbins[gi] = 0u;
    GroupMemoryBarrierWithGroupSync();
    if (at.x < PX && at.y < PY) {
        float2 size = float2(width, height);
        float2 cell = size / float2(PX, PY);
        float lsum = 0.0, lmax = 0.0, zsum = 0.0;
        uint valid = 0u;
        for (uint k = 0u; k < 4u; k++) {
            int2 p = int2((float2(at.xy) + float2(k & 1u, k >> 1u) * 0.5 + 0.25) * cell);
            float z = seen(p, size).z;
            if (z > 900.0) continue;
            float3 c = max(raw_light.Load(int3(clamp(p, int2(0, 0), int2(size) - 1), 0)), 0.0);
            if (!ok3(c) || garbage(c)) continue;
            float l = dot(c, LUMA);
            lsum += l;
            lmax = max(lmax, l);
            zsum += z;
            valid += 1u;
            uint ignored;
            InterlockedAdd(gs_rbins[octave(l)], 1u, ignored);
        }
        float local_l = valid >= 3u ? (lsum - lmax) / float(valid - 1u) : (valid > 0u ? lsum / float(valid) : 0.0);
        float local_z = valid > 0u ? zsum / float(valid) : 1000.0;
        sky[LOCAL_RAW + at.y * PX + at.x] = float4(local_l, float(valid), local_z, 0.0);
    }
    GroupMemoryBarrierWithGroupSync();
    if (gi < BINS) {
        uint cnt = gs_rbins[gi];
        if (cnt > 0u) {
            uint ignored;
            stats.InterlockedAdd(TALLY + 4u * gi, cnt, ignored);
        }
    }
}
#endif

#ifdef SKY
// The title's sky probe (R9G9B9E5 cube): what its program for the rays that
// miss (`CS_RayMiss`) returns, more or less.
TextureCube<float3> sky_probe : register(t2);
SamplerState smooth : register(s0);

// Directions spread evenly over the sphere (a Fibonacci spiral).
float3 probe_dir(uint i) {
    float z = 1.0 - (float(i) + 0.5) * (2.0 / PROBE_N);
    float r = sqrt(saturate(1.0 - z * z));
    float a = float(i) * 2.399963;
    return float3(r * cos(a), z, r * sin(a));
}
float3 probe_at(uint i) {
    float3 c = max(sky_probe.SampleLevel(smooth, probe_dir(i), 0.0), 0.0);
    return any(isnan(c)) || any(isinf(c)) ? 0.0 : c;
}

groupshared float4 gs_spos[64];
groupshared float gs_lo[64];
groupshared float gs_hi[64];
groupshared uint gs_bcnt[BANDS];
groupshared uint gs_bclr[BANDS];
groupshared uint gs_pbins[BINS];
groupshared float gs_ptop;
groupshared float3 gs_psum[64];

// Standalone 1-group pass that computes the 8 elevation sky bands (used by
// live runs where `gather` already populated `sky[0..PX*PY]`).
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void sky_bands(uint3 gtid : SV_GroupThreadID) {
    uint tid = gtid.x;
    float lo = 1.0, hi = -1.0;
    for (uint i = tid; i < CELLS; i += 64u) {
        float y = normalize(cells[CELLS + 1 + i].xyz + float3(0, 0, 1e-6)).y;
        lo = min(lo, y);
        hi = max(hi, y);
    }
    gs_lo[tid] = lo;
    gs_hi[tid] = hi;
    if (tid < BANDS) {
        gs_bcnt[tid] = 0u;
        gs_bclr[tid] = 0u;
    }
    GroupMemoryBarrierWithGroupSync();
    for (uint s = 32u; s > 0u; s >>= 1u) {
        if (tid < s) {
            gs_lo[tid] = min(gs_lo[tid], gs_lo[tid + s]);
            gs_hi[tid] = max(gs_hi[tid], gs_hi[tid + s]);
        }
        GroupMemoryBarrierWithGroupSync();
    }
    float low = gs_lo[0], high = gs_hi[0];
    float tall = max(high - low, 1e-4) / BANDS;
    for (uint j = tid; j < CELLS; j += 64u) {
        float4 c = cells[CELLS + 1 + j];
        float y = normalize(c.xyz + float3(0, 0, 1e-6)).y;
        uint b = min(uint((y - low) / tall), BANDS - 1u);
        uint ig;
        InterlockedAdd(gs_bcnt[b], 1u, ig);
        if (c.z > 900.0) InterlockedAdd(gs_bclr[b], 1u, ig);
    }
    GroupMemoryBarrierWithGroupSync();
    if (tid < BANDS) {
        float counted = float(gs_bcnt[tid]);
        float clear = float(gs_bclr[tid]);
        sky[PX * PY + tid] = float4(counted > 0.0 ? clear / counted : -1.0, counted, low, high);
    }
}

// Fast local-gate smoothing for live runs where `gather` already wrote
// `sky[0..PX*PY]` and `sky_bands` wrote `sky[PX*PY..PX*PY+BANDS]`.
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void sky_local(uint3 at : SV_DispatchThreadID) {
    if (at.x >= PX || at.y >= PY) return;
    float2 size = float2(width, height);
    float4 raw_here = sky[LOCAL_RAW + at.y * PX + at.x];
    float ref_z = raw_here.y > 0.0 ? raw_here.z : seen(int2((float2(at.xy) + 0.5) * size / float2(PX, PY)), size).z;
    float local_sum = 0.0, local_w = 0.0;
    for (int dy = -4; dy <= 4; dy += 2) {
        for (int dx = -4; dx <= 4; dx += 2) {
            int2 nb = clamp(int2(at.xy) + int2(dx, dy), int2(0, 0), int2(PX, PY) - 1);
            float4 s = sky[LOCAL_RAW + uint(nb.y * PX + nb.x)];
            if (s.y <= 0.0) continue;
            float dz = abs(s.z - ref_z) / max(ref_z, 0.1);
            float w = s.y / (0.15 + dz);
            local_sum += w * s.x;
            local_w += w;
        }
    }
    sky[LOCAL_AT + at.y * PX + at.x] = local_w > 0.0 ? float4(local_sum / local_w, 1.0, 0.0, 0.0) : float4(0.0, 0.0, 0.0, 0.0);
}

// Full standalone sky pass (for the frame replayer's `--reflect`): LDS-tiled
// sky share at 160x90, depth-aware LOCAL_AT filter, parallel 8 elevation bands,
// and optional sky probe sampling when `fresh > 0`.
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void sky_share(uint3 at : SV_DispatchThreadID, uint3 gid : SV_GroupID, uint gi : SV_GroupIndex) {
    bool valid = at.x < PX && at.y < PY;
    float2 size = float2(width, height);
    float3 p = valid ? seen(int2((float2(at.xy) + 0.5) * size / float2(PX, PY)), size) : float3(0, 0, 1);
    float r2 = 0.25 + 0.0025 * p.z * p.z;
    float whole = 0, share = 0;
    float3 toward = 0, open = 0;
    for (uint base = 0u; base < CELLS; base += 64u) {
        gs_spos[gi] = cells[CELLS + 1 + base + gi];
        GroupMemoryBarrierWithGroupSync();
        if (valid) {
            for (uint k = 0u; k < 64u; k++) {
                float4 c = gs_spos[k];
                float3 d = c.xyz - p;
                float dd = dot(d, d);
                float w = c.w * rcp(dd + r2);
                float3 dir = d * rsqrt(dd + 0.25 * r2);
                whole += w;
                toward += w * dir;
                if (c.z > 900.0) {
                    share += w;
                    open += w * dir;
                }
            }
        }
        GroupMemoryBarrierWithGroupSync();
    }
    if (valid) {
        whole = max(whole, 1e-6);
        share /= whole;
        sky[at.y * PX + at.x] = float4(open / whole - share * (toward / whole), share);
        float4 raw_here = sky[LOCAL_RAW + at.y * PX + at.x];
        float ref_z = raw_here.y > 0.0 ? raw_here.z : p.z;
        float local_sum = 0.0, local_w = 0.0;
        for (int dy = -4; dy <= 4; dy += 2) {
            for (int dx = -4; dx <= 4; dx += 2) {
                int2 nb = clamp(int2(at.xy) + int2(dx, dy), int2(0, 0), int2(PX, PY) - 1);
                float4 s = sky[LOCAL_RAW + uint(nb.y * PX + nb.x)];
                if (s.y <= 0.0) continue;
                float dz = abs(s.z - ref_z) / max(ref_z, 0.1);
                float w = s.y / (0.15 + dz);
                local_sum += w * s.x;
                local_w += w;
            }
        }
        sky[LOCAL_AT + at.y * PX + at.x] = local_w > 0.0 ? float4(local_sum / local_w, 1.0, 0.0, 0.0) : float4(0.0, 0.0, 0.0, 0.0);
    }
    // Group (0, 0) computes the 8 elevation bands (and sky probe if `fresh > 0`)
    // in parallel across its 64 threads (uniform control flow for the group).
    if (gid.x == 0u && gid.y == 0u) {
        float lo = 1.0, hi = -1.0;
        for (uint i = gi; i < CELLS; i += 64u) {
            float y = normalize(cells[CELLS + 1 + i].xyz + float3(0, 0, 1e-6)).y;
            lo = min(lo, y);
            hi = max(hi, y);
        }
        gs_lo[gi] = lo;
        gs_hi[gi] = hi;
        if (gi < BANDS) {
            gs_bcnt[gi] = 0u;
            gs_bclr[gi] = 0u;
        }
        GroupMemoryBarrierWithGroupSync();
        for (uint s = 32u; s > 0u; s >>= 1u) {
            if (gi < s) {
                gs_lo[gi] = min(gs_lo[gi], gs_lo[gi + s]);
                gs_hi[gi] = max(gs_hi[gi], gs_hi[gi + s]);
            }
            GroupMemoryBarrierWithGroupSync();
        }
        float low = gs_lo[0], high = gs_hi[0];
        float tall = max(high - low, 1e-4) / BANDS;
        for (uint j = gi; j < CELLS; j += 64u) {
            float4 c = cells[CELLS + 1 + j];
            float y = normalize(c.xyz + float3(0, 0, 1e-6)).y;
            uint b = min(uint((y - low) / tall), BANDS - 1u);
            uint ig;
            InterlockedAdd(gs_bcnt[b], 1u, ig);
            if (c.z > 900.0) InterlockedAdd(gs_bclr[b], 1u, ig);
        }
        GroupMemoryBarrierWithGroupSync();
        if (gi < BANDS) {
            float counted = float(gs_bcnt[gi]);
            float clear = float(gs_bclr[gi]);
            sky[PX * PY + gi] = float4(counted > 0.0 ? clear / counted : -1.0, counted, low, high);
        }
        if (fresh > 0.0) {
            if (gi < BINS) gs_pbins[gi] = 0u;
            GroupMemoryBarrierWithGroupSync();
            float3 samples[4];
            for (uint k = 0u; k < 4u; k++) {
                float3 sc = probe_at(gi + k * 64u);
                samples[k] = sc;
                uint ig;
                InterlockedAdd(gs_pbins[octave(dot(sc, LUMA))], 1u, ig);
            }
            GroupMemoryBarrierWithGroupSync();
            if (gi == 0u) {
                uint bins[BINS];
                for (uint o = 0u; o < BINS; o++) bins[o] = gs_pbins[o];
                gs_ptop = 8.0 * max(quantile(bins, 0.5), 1e-6);
            }
            GroupMemoryBarrierWithGroupSync();
            float top = gs_ptop;
            float3 psum = 0;
            for (uint k = 0u; k < 4u; k++) {
                float3 sc = samples[k];
                float l = dot(sc, LUMA);
                psum += l > top ? sc * (top / l) : sc;
            }
            gs_psum[gi] = psum;
            GroupMemoryBarrierWithGroupSync();
            for (uint s = 32u; s > 0u; s >>= 1u) {
                if (gi < s) gs_psum[gi] += gs_psum[gi + s];
                GroupMemoryBarrierWithGroupSync();
            }
            if (gi == 0u) {
                stats.Store4(PROBE_AT, asuint(float4(gs_psum[0] / PROBE_N, 1.0)));
            }
        }
    }
}

// Parallel 64-thread sky probe sampler run after `CS_RayMiss` (4 cached
// cube fetches per lane instead of 512 serial fetches on 1 thread).
[RootSignature(RS)]
[numthreads(64, 1, 1)]
void sample_probe(uint3 gtid : SV_GroupThreadID) {
    uint tid = gtid.x;
    if (fresh <= 0.0) {
        if (tid == 0u) stats.Store4(PROBE_AT, asuint(float4(0, 0, 0, 0)));
        return;
    }
    if (tid < BINS) gs_pbins[tid] = 0u;
    GroupMemoryBarrierWithGroupSync();
    float3 samples[4];
    for (uint k = 0u; k < 4u; k++) {
        float3 sc = probe_at(tid + k * 64u);
        samples[k] = sc;
        uint ig;
        InterlockedAdd(gs_pbins[octave(dot(sc, LUMA))], 1u, ig);
    }
    GroupMemoryBarrierWithGroupSync();
    if (tid == 0u) {
        uint bins[BINS];
        for (uint o = 0u; o < BINS; o++) bins[o] = gs_pbins[o];
        gs_ptop = 8.0 * max(quantile(bins, 0.5), 1e-6);
    }
    GroupMemoryBarrierWithGroupSync();
    float top = gs_ptop;
    float3 psum = 0;
    for (uint k = 0u; k < 4u; k++) {
        float3 sc = samples[k];
        float l = dot(sc, LUMA);
        psum += l > top ? sc * (top / l) : sc;
    }
    gs_psum[tid] = psum;
    GroupMemoryBarrierWithGroupSync();
    for (uint s = 32u; s > 0u; s >>= 1u) {
        if (tid < s) gs_psum[tid] += gs_psum[tid + s];
        GroupMemoryBarrierWithGroupSync();
    }
    if (tid == 0u) {
        stats.Store4(PROBE_AT, asuint(float4(gs_psum[0] / PROBE_N, 1.0)));
    }
}
#endif

#ifdef MIRROR
// The reflections the title resolved: what a pixel reflects is no more
// than `most` times the light the estimate has for the reflected direction,
// except where the sky is seen that way; `air` (`least`) times it at least.
RWTexture2D<uint> light : register(u0);
groupshared float4 gs_mbands[BANDS];
groupshared float gs_msky_open;
groupshared float gs_mglobal_open;
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void mirror(uint3 at : SV_DispatchThreadID, uint gi : SV_GroupIndex) {
    if (gi < BANDS) gs_mbands[gi] = sky[PX * PY + gi];
    GroupMemoryBarrierWithGroupSync();
    if (gi == 0u) {
        float clear = 0, counted = 0;
        for (uint k = 0u; k < BANDS; k++) {
            float4 band = gs_mbands[k];
            clear += max(band.x, 0.0) * band.y;
            counted += band.y;
        }
        gs_msky_open = smoothstep(0.03, 0.15, clear / max(counted, 1.0));
        float gt = title_light();
        float gl = sky_lit_of(gt);
        float go = 0.0;
        if (constant >= 0.0) go = max(go, gl * gs_msky_open);
        if (constant > -1.5) go = max(go, gl * outdoors_of(gt));
        gs_mglobal_open = go;
    }
    GroupMemoryBarrierWithGroupSync();
    // Global-gate outdoor fast path: entire workgroup exits before any depth
    // or texture reads.
    if (probe == 0u && air <= 0.0 && jump <= 0.0 && gs_mglobal_open >= 1.0) return;
    if (at.x >= width || at.y >= height) return;
    float2 size = float2(width, height);
    int2 p = int2(at.xy);
    float3 c = seen(p, size);
    // The sky itself (checked before loading 4 neighbor depths in `normal_at`).
    if (c.z > 900.0) return;

    uint q[4];
    float w[4];
    around(p, size, c.z, noise_at(p), q, w);
    float local_sum = 0, local_w = 0;
    if (probe != 0u) {
        for (int k = 0; k < 4; k++) {
            float4 lt = sky[LOCAL_AT + q[k]];
            if (lt.y > 0.0) {
                local_sum += w[k] * lt.x;
                local_w += w[k];
            }
        }
    }
    float place_title = local_w > 0.0 ? local_sum / local_w : title_light();
    float lit = sky_lit_of(place_title);
    float view_open = 0.0;
    if (constant >= 0.0) view_open = max(view_open, lit * gs_msky_open);
    if (constant > -1.5) view_open = max(view_open, lit * outdoors_of(place_title));
    // Local-gate outdoor fast path: skip neighbor depths, SH, unpack, and write.
    if (view_open >= 1.0 && air <= 0.0 && jump <= 0.0) return;

    float3 l = seen(p + int2(-1, 0), size), r_nb = seen(p + int2(1, 0), size);
    float3 u = seen(p + int2(0, -1), size), d_nb = seen(p + int2(0, 1), size);
    float3 dx = abs(l.z - c.z) < abs(r_nb.z - c.z) ? c - l : r_nb - c;
    float3 dy = abs(u.z - c.z) < abs(d_nb.z - c.z) ? c - u : d_nb - c;
    float3 n = normalize(cross(dy, dx) + float3(0, 0, -1e-9));
    if (dot(n, c) > 0.0) n = -n;
    float3 r = reflect(normalize(c), n);

    float4 sr = 0, sg = 0, sb = 0, so = 0;
    float sum = 0;
    for (int k = 0; k < 4; k++) {
        uint at0 = q[k] * 3;
        sr += w[k] * points[at0];
        sg += w[k] * points[at0 + 1];
        sb += w[k] * points[at0 + 2];
        so += w[k] * sky[q[k]];
        sum += w[k];
    }
    float3 all = float3(sr.w, sg.w, sb.w) / sum;
    float3 found = all + 1.5 * float3(dot(sr.xyz, r), dot(sg.xyz, r), dot(sb.xyz, r)) / sum;
    found = clamp(found, 0.1 * all, 3.0 * all) * level;
    // Where the sky is seen that way: by the points around for directions
    // into the picture, by the view's bands of height for those back
    // towards the eye (which the screen does not show).
    float near_open = saturate(so.w / sum + 2.0 * dot(so.xyz, r) / sum);
    float4 lowest = gs_mbands[0];
    float b = saturate((r.y - lowest.z) / max(lowest.w - lowest.z, 1e-4)) * BANDS - 0.5;
    uint b0 = uint(clamp(floor(b), 0.0, BANDS - 1.0)), b1 = min(b0 + 1, BANDS - 1);
    float s0 = gs_mbands[b0].x, s1 = gs_mbands[b1].x;
    s0 = s0 < 0.0 ? max(s1, 0.0) : s0;
    s1 = s1 < 0.0 ? s0 : s1;
    float far_open = lerp(s0, s1, saturate(b - float(b0)));
    float occl = shade_open(p, size);
    float open = max(lerp(far_open, near_open, saturate(r.z * 2.0)), view_open) * occl;
    if (open >= 1.0 && air <= 0.0) return;

    float3 was = unpack(light[p]);
    float has = energy(was);
    // No less than `most` times this place's title light either.
    float cap = most * max(dot(found, LUMA), place_title * occl);
    float top = lerp(cap, max(has, cap), open);
    bool modified = false;
    if (has > top) {
        float scale = top / max(has, 1e-6);
        was *= scale;
        // When heavily clamped (sky miss indoors, not a nearby colored SSR
        // hit), shift the sky's blue/purple tint toward the directional room
        // color.
        float fl = dot(found, LUMA);
        if (fl > 1e-5) {
            float3 room_tint = found * (top / fl);
            was = lerp(was, room_tint, smoothstep(0.45, 0.1, scale));
        }
        modified = true;
    }
    if (air > 0.0) {
        float3 floor_v = air * found;
        if (any(floor_v > was)) {
            was = max(was, floor_v);
            modified = true;
        }
    }
    if (modified) {
        light[p] = pack(was);
    }
}
#endif

#if defined(SECONDARY_U32) || defined(SECONDARY_F32) || defined(SECONDARY_F16)
// Secondary views (CS_ApplyProbeIrradiance: pause menu, wardrobe, mirrors)
// where screen probes do not run: depth-based crease AO + neutral/room fill
// for black probe misses and indoor sky-blue clamp.
float3 secondary_shade(int2 p, float3 was) {
    float2 size = float2(width, height);
    float3 c;
    float3 n = normal_at(p, size, c);
    if (c.z > 900.0) return was;
    float open = 1.0;
    float px = min(radius * size.y / (2.0 * tan_y * c.z), 96.0);
    float noise = noise_at(p);
    if (strength > 0.0 && px >= 1.5 && c.z < 400.0) {
        float sum = 0.0;
        const int N = 12;
        for (int i = 0; i < N; i++) {
            float a = i * 2.399963 + noise * 6.2831853;
            float2 o = float2(cos(a), sin(a)) * (sqrt((i + 0.5) / N) * px);
            float3 v = seen(p + int2(round(o)), size) - c;
            float vv = dot(v, v);
            float over = dot(v, n) - 0.004 * c.z - 0.005;
            sum += max(over, 0.0) / sqrt(vv + 1e-6) * saturate(1.0 - vv / (radius * radius));
        }
        open = saturate(1.0 - strength * 2.0 * sum / N);
    }
    float4 slow = cells[CELLS];
    float3 neutral = float3(0.16, 0.15, 0.14);
    float3 base = slow.a > 0.0 ? lerp(clamp(slow.rgb, 0.04, 1.5), neutral, 0.35) : neutral;
    float3 fill = base * level * open;
    if (!ok3(was) || garbage(was)) was = 0.0;
    float has = dot(was, LUMA);
    float fl = max(dot(fill, LUMA), 1e-5);
    // Raise black/near-black probe misses without washing out direct lighting.
    float miss = 1.0 - smoothstep(0.005, 0.03, has);
    was = max(was, fill * miss);
    // Bound extreme sky-blue probe misses indoors when clearly blue-shifted.
    if (has > 4.0 * fl && was.b > 1.35 * max(was.r, was.g)) {
        float top = 4.0 * fl;
        float scale = top / max(has, 1e-6);
        float3 room_tint = fill * (top / fl);
        was = lerp(was * scale, room_tint, smoothstep(0.35, 0.1, scale));
    }
    return was;
}
#endif

#ifdef SECONDARY_U32
RWTexture2D<uint> light : register(u0);
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void secondary_u32(uint3 at : SV_DispatchThreadID) {
    if (at.x >= width || at.y >= height) return;
    int2 p = int2(at.xy);
    float3 was = unpack(light[p]);
    light[p] = pack(secondary_shade(p, was));
}
#endif

#ifdef SECONDARY_F32
RWTexture2D<float3> light_f32 : register(u0);
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void secondary_f32(uint3 at : SV_DispatchThreadID) {
    if (at.x >= width || at.y >= height) return;
    int2 p = int2(at.xy);
    float3 was = max(light_f32[p], 0.0);
    light_f32[p] = secondary_shade(p, was);
}
#endif

#ifdef SECONDARY_F16
RWTexture2D<float4> light_f16 : register(u0);
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void secondary_f16(uint3 at : SV_DispatchThreadID) {
    if (at.x >= width || at.y >= height) return;
    int2 p = int2(at.xy);
    float4 was = light_f16[p];
    light_f16[p] = float4(secondary_shade(p, max(was.rgb, 0.0)), was.a);
}
#endif

#if defined(LIGHTS) || defined(RAYMISS)
struct CamFrame {
    float3 pos;
    float near_z;
    float3 right;
    float tan_x;
    float3 up;
    float tan_y;
    float3 forward;
    float far_z;
    bool valid;
};

CamFrame decode_view288(ByteAddressBuffer view_buf) {
    CamFrame cf;
    cf.pos = 0; cf.right = float3(1, 0, 0); cf.up = float3(0, 1, 0); cf.forward = float3(0, 0, 1);
    cf.near_z = 0.1; cf.far_z = 10000.0; cf.tan_x = 0.8; cf.tan_y = 0.45; cf.valid = false;
    float4 d0 = asfloat(view_buf.Load4(0));
    float4 d4 = asfloat(view_buf.Load4(16));
    float4 d8 = asfloat(view_buf.Load4(32));
    float4 d12 = asfloat(view_buf.Load4(48));
    float tx = d0.x, ty = d0.y, pa = d0.z, nz = d12.y, fz = d12.z;
    if (!ok1(tx) || !ok1(ty) || !ok1(pa) || !ok1(nz) || !ok1(fz)) return cf;
    if (tx < 0.01 || tx > 10.0 || ty < 0.01 || ty > 10.0 || nz < 1e-4 || nz > 100.0 || fz <= nz * 2.0 || fz >= 1e7) return cf;
    if (abs(pa - (-nz * fz / (fz - nz))) > 0.01 * nz) return cf;
    float3 r = float3(d4.x, d4.w, d8.z) / tx;
    float3 u = float3(d4.y, d8.x, d8.w) / ty;
    float3 f = float3(d4.z, d8.y, d12.x);
    float rl = length(r), ul = length(u), fl = length(f);
    if (!ok3(r) || !ok3(u) || !ok3(f) || rl < 1e-4 || ul < 1e-4 || fl < 1e-4) return cf;
    cf.right = r / rl;
    cf.up = u / ul;
    cf.forward = f / fl;
    cf.tan_x = tx;
    cf.tan_y = ty;
    cf.near_z = nz;
    cf.far_z = fz;
    // Solve world camera position from frustum side planes 0, 1, 2 (d[40..51])
    // and verify against plane 3 (d[52..55]).
    float4 p0 = asfloat(view_buf.Load4(160));
    float4 p1 = asfloat(view_buf.Load4(176));
    float4 p2 = asfloat(view_buf.Load4(192));
    float4 p3 = asfloat(view_buf.Load4(208));
    float3 c12 = cross(p1.xyz, p2.xyz);
    float3 c20 = cross(p2.xyz, p0.xyz);
    float3 c01 = cross(p0.xyz, p1.xyz);
    float det = dot(p0.xyz, c12);
    if (!ok1(det) || abs(det) < 1e-6) return cf;
    float3 pos = (-p0.w * c12 - p1.w * c20 - p2.w * c01) / det;
    if (!ok3(pos) || abs(dot(p3.xyz, pos) + p3.w) > 0.05) return cf;
    cf.pos = pos;
    cf.valid = true;
    return cf;
}


#endif

#ifdef LIGHTS
// Rank 8: extract up to 32 nearby off-screen local lights from the title's
// uploaded 384 x 512 B light list ((0, 88)) + 384 x 16 B color table ((0, 104))
// using view288 ((1, 32)), storing view-space entries in `extra`.
ByteAddressBuffer light_list : register(t0);
ByteAddressBuffer light_colors : register(t1);
ByteAddressBuffer view_buf : register(t2);
groupshared uint gs_count;
groupshared CamFrame gs_lcf;
groupshared float4 gs_pos[MAX_LIGHTS];
groupshared float4 gs_col[MAX_LIGHTS];

[RootSignature(RS)]
[numthreads(64, 1, 1)]
void gather_lights(uint3 gtid : SV_GroupThreadID) {
    uint tid = gtid.x;
    if (tid == 0u) {
        gs_count = 0u;
        gs_lcf = decode_view288(view_buf);
    }
    GroupMemoryBarrierWithGroupSync();

    CamFrame cf = gs_lcf;
    if (cf.valid) {
        for (uint idx = tid; idx < 384u; idx += 64u) {
            uint base = idx * 512u;
            uint4 w03 = light_list.Load4(base);
            float3 lpos = asfloat(w03.xyz);
            float inv_r2 = f16tof32(w03.w & 0xffffu);
            float lrad = f16tof32(w03.w >> 16u);
            if (!ok3(lpos) || !ok1(inv_r2) || !ok1(lrad)) continue;
            if (lrad < 0.25 || lrad > 80.0 || inv_r2 < 1e-6 || inv_r2 > 100.0) continue;

            uint4 w47 = light_list.Load4(base + 16u);
            uint cidx = w47.x & 0x1ffu;
            if (cidx >= 384u) continue;
            uint ltype = w47.z >> 30u;

            float3 rel = lpos - cf.pos;
            float dist = length(rel);
            float reach = min(lrad + 10.0, 28.0);
            if (dist < 0.05 || dist > reach) continue;

            float3 pos_vs = float3(dot(rel, cf.right), dot(rel, cf.up), dot(rel, cf.forward));
            // Only gather off-screen / behind-camera lights; on-screen lamps
            // are already represented in the 64x36 radiance cells.
            float offscreen = 1.0;
            if (pos_vs.z > 0.2) {
                float nx = abs(pos_vs.x / (pos_vs.z * cf.tan_x));
                float ny = abs(pos_vs.y / (pos_vs.z * cf.tan_y));
                offscreen = smoothstep(0.85, 1.15, max(nx, ny));
            }
            if (offscreen <= 0.02) continue;

            float4 col4 = asfloat(light_colors.Load4(cidx * 16u));
            float3 col = max(col4.rgb, 0.0);
            if (!ok3(col)) continue;
            float luma = dot(col, LUMA);
            if (luma < 0.05) continue;
            // Attenuate narrow spotlights and cap extreme single-light intensity
            // to keep behind-wall lights from blowing out dark rooms.
            float scale = offscreen * (ltype == 1u ? 0.5 : 1.0);
            if (luma * scale > 15.0) scale = 15.0 / luma;
            col *= scale;

            uint slot;
            InterlockedAdd(gs_count, 1u, slot);
            if (slot < MAX_LIGHTS) {
                gs_pos[slot] = float4(pos_vs, lrad);
                gs_col[slot] = float4(col, inv_r2);
            }
        }
    }
    GroupMemoryBarrierWithGroupSync();

    uint total = min(gs_count, MAX_LIGHTS);
    if (tid == 0u) {
        extra.Store(76u, total);
    }
    if (tid < total) {
        uint off = EXTRA_LIGHTS + tid * 32u;
        extra.Store4(off, asuint(gs_pos[tid]));
        extra.Store4(off + 16u, asuint(gs_col[tid]));
    }
}
#endif

#ifdef ADD_LIGHTS
// Rank 8: add the gathered off-screen local lights into the 160x90 spherical
// harmonic `points` right after `gather`, bounded relative to room luma to
// limit wall-leak.
groupshared uint gs_nlights;
groupshared float4 gs_alp[MAX_LIGHTS];
groupshared float4 gs_alc[MAX_LIGHTS];
[RootSignature(RS)]
[numthreads(8, 8, 1)]
void add_lights(uint3 at : SV_DispatchThreadID, uint gi : SV_GroupIndex) {
    if (gi == 0u) {
        gs_nlights = level > 0.0 ? min(extra.Load(76u), MAX_LIGHTS) : 0u;
    }
    GroupMemoryBarrierWithGroupSync();
    uint n = gs_nlights;
    if (n == 0u) return;
    if (gi < n) {
        uint off = EXTRA_LIGHTS + gi * 32u;
        gs_alp[gi] = asfloat(extra.Load4(off));
        gs_alc[gi] = asfloat(extra.Load4(off + 16u));
    }
    GroupMemoryBarrierWithGroupSync();
    if (at.x >= PX || at.y >= PY) return;

    float2 size = float2(width, height);
    float3 p = seen(int2((float2(at.xy) + 0.5) * size / float2(PX, PY)), size);
    if (p.z > 900.0) return;

    float3 add_rgb = 0;
    float3 add_r = 0, add_g = 0, add_b = 0;
    for (uint i = 0u; i < n; i++) {
        float4 lp = gs_alp[i];
        float4 lc = gs_alc[i];
        float3 d = lp.xyz - p;
        float dd = dot(d, d);
        float fall = saturate(1.0 - dd * lc.w);
        fall *= fall;
        if (fall <= 1e-4) continue;
        float atten = fall / (1.0 + dd * 0.5);
        float3 dir = d * rsqrt(dd + 0.25);
        float3 contrib = lc.rgb * atten;
        add_rgb += contrib;
        add_r += contrib.r * dir;
        add_g += contrib.g * dir;
        add_b += contrib.b * dir;
    }
    float gain = level * 0.35;
    add_rgb *= gain;
    add_r *= gain;
    add_g *= gain;
    add_b *= gain;
    float add_luma = dot(add_rgb, LUMA);
    if (add_luma <= 1e-6) return;
    float base_luma = max(dot(cells[CELLS].rgb, LUMA), 0.02);
    float cap = 2.5 * base_luma + 0.35;
    if (add_luma > cap) {
        float k = cap / add_luma;
        add_rgb *= k;
        add_r *= k;
        add_g *= k;
        add_b *= k;
    }
    uint at0 = (at.y * PX + at.x) * 3u;
    points[at0] += float4(add_r, add_rgb.r);
    points[at0 + 1u] += float4(add_g, add_rgb.g);
    points[at0 + 2u] += float4(add_b, add_rgb.b);
}
#endif

#ifdef RAYMISS
// Rank 3a: bound missed reflection rays in-place after CS_RayMiss (1280x720
// R11G11B10F at (1, 104)) before spatial/temporal denoising, using each ray's
// own 12+12-bit octahedral world direction from (1, 88).
Texture2D<uint> ray_meta : register(t1);
ByteAddressBuffer view_buf : register(t2);
RWTexture2D<float3> ray_out : register(u0);
groupshared CamFrame gs_rcf;
groupshared float4 gs_rbands[BANDS];
groupshared float gs_rsky_open;
groupshared float gs_rglobal_open;

[RootSignature(RS)]
[numthreads(8, 8, 1)]
void bound_raymiss(uint3 at : SV_DispatchThreadID, uint gi : SV_GroupIndex) {
    if (gi < BANDS) gs_rbands[gi] = sky[PX * PY + gi];
    if (gi == 0u) gs_rcf = decode_view288(view_buf);
    GroupMemoryBarrierWithGroupSync();
    if (gi == 0u) {
        float clear = 0, counted = 0;
        for (uint band = 0u; band < BANDS; band++) {
            float4 bd = gs_rbands[band];
            clear += max(bd.x, 0.0) * bd.y;
            counted += bd.y;
        }
        gs_rsky_open = smoothstep(0.03, 0.15, clear / max(counted, 1.0));
        float gt = title_light();
        float gl = sky_lit_of(gt);
        gs_rglobal_open = max(gl * gs_rsky_open, gl * outdoors_of(gt));
    }
    GroupMemoryBarrierWithGroupSync();
    if (probe == 0u && air <= 0.0 && jump <= 0.0 && gs_rglobal_open >= 1.0) return;
    if (at.x >= width || at.y >= height) return;
    int2 p = int2(at.xy);
    uint packed = ray_meta.Load(int3(p, 0));
    // (packed >> 30) == 1 marks an SSR hit; only missed rays are bounded.
    if ((packed >> 30) == 1u) return;
    float2 size = float2(width, height);
    float3 c = seen(p, size);
    if (c.z > 900.0) return;

    uint q[4];
    float w[4];
    around(p, size, c.z, noise_at(p), q, w);
    float local_sum = 0, local_w = 0;
    if (probe != 0u) {
        for (int k = 0; k < 4; k++) {
            float4 lt = sky[LOCAL_AT + q[k]];
            if (lt.y > 0.0) {
                local_sum += w[k] * lt.x;
                local_w += w[k];
            }
        }
    }
    float place_title = local_w > 0.0 ? local_sum / local_w : title_light();
    float lit = sky_lit_of(place_title);
    float view_open = max(lit * gs_rsky_open, lit * outdoors_of(place_title));
    if (view_open >= 1.0 && air <= 0.0 && jump <= 0.0) return;

    // Unpack CS_RayMiss's exact 12+12-bit octahedral world ray direction.
    float ox = float(packed & 0xfffu) * (2.0 / 4095.0) - 1.0;
    float oy = float((packed >> 12) & 0xfffu) * (2.0 / 4095.0) - 1.0;
    float oz = 1.0 - abs(ox) - abs(oy);
    float t = saturate(-oz);
    ox += (ox >= 0.0) ? -t : t;
    oy += (oy >= 0.0) ? -t : t;
    float3 world_dir = normalize(float3(ox, oy, oz));

    CamFrame cf = gs_rcf;
    float3 r = cf.valid
        ? normalize(float3(dot(world_dir, cf.right), dot(world_dir, cf.up), dot(world_dir, cf.forward)))
        : normalize(c);

    float4 sr = 0, sg = 0, sb = 0, so = 0;
    float sum = 0;
    for (int k = 0; k < 4; k++) {
        uint at0 = q[k] * 3;
        sr += w[k] * points[at0];
        sg += w[k] * points[at0 + 1];
        sb += w[k] * points[at0 + 2];
        so += w[k] * sky[q[k]];
        sum += w[k];
    }
    float3 all = float3(sr.w, sg.w, sb.w) / sum;
    float3 found = all + 1.5 * float3(dot(sr.xyz, r), dot(sg.xyz, r), dot(sb.xyz, r)) / sum;
    found = clamp(found, 0.1 * all, 3.0 * all) * level;

    float near_open = saturate(so.w / sum + 2.0 * dot(so.xyz, r) / sum);
    float4 lowest = gs_rbands[0];
    float b = saturate((r.y - lowest.z) / max(lowest.w - lowest.z, 1e-4)) * BANDS - 0.5;
    uint b0 = uint(clamp(floor(b), 0.0, BANDS - 1.0)), b1 = min(b0 + 1, BANDS - 1);
    float s0 = gs_rbands[b0].x, s1 = gs_rbands[b1].x;
    s0 = s0 < 0.0 ? max(s1, 0.0) : s0;
    s1 = s1 < 0.0 ? s0 : s1;
    float far_open = lerp(s0, s1, saturate(b - float(b0)));
    float occl = shade_open(p, size);
    float open = max(lerp(far_open, near_open, saturate(r.z * 2.0)), view_open) * occl;
    if (open >= 1.0 && air <= 0.0) return;

    float3 raw_was = ray_out[p];
    bool bad = !ok3(raw_was) || any(raw_was < 0.0);
    float3 was = bad ? float3(0, 0, 0) : raw_was;
    float has = energy(was);
    float cap = most * max(dot(found, LUMA), place_title * occl);
    float top = lerp(cap, max(has, cap), open);
    bool modified = bad;
    if (has > top) {
        float scale = top / max(has, 1e-6);
        was *= scale;
        float fl = dot(found, LUMA);
        if (fl > 1e-5) {
            float3 room_tint = found * (top / fl);
            was = lerp(was, room_tint, smoothstep(0.45, 0.1, scale));
        }
        modified = true;
    }
    if (air > 0.0) {
        float3 floor_v = air * found;
        if (any(floor_v > was)) {
            was = max(was, floor_v);
            modified = true;
        }
    }
    if (modified) {
        ray_out[p] = was;
    }
}
#endif
