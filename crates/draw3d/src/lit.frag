FROM_VERTEX vec2 v_uv;
FROM_VERTEX vec4 v_color;
FROM_VERTEX vec3 v_world;
FROM_VERTEX vec4 v_view;
FROM_VERTEX vec3 v_normal;
FROM_VERTEX vec4 v_tangent;
FROM_VERTEX vec3 v_shadow;
FROM_VERTEX vec3 v_light_normal;

uniform sampler2D t_base;
uniform sampler2D t_normal;
uniform sampler2D t_mr;
uniform sampler2D t_emissive;
uniform sampler2D t_occlusion;
uniform sampler2D t_shadow;

uniform vec4 u_surface;  // metallic, roughness, normal scale, alpha mode/cutoff
uniform vec4 u_emission; // linear radiance, unlit flag
uniform vec4 u_sun;      // direction to sun, depth bias
uniform vec4 u_light;    // radiance, shadow texel width (zero disables)
uniform vec4 u_ambient;  // sky color, exposure
uniform vec4 u_fog;      // display color, density
uniform vec4 u_lamps[4]; // position, inverse range
uniform vec4 u_powers[4];

const float INV_PI = 0.318309886;

vec3 safeUnit(vec3 v) {
    return v * inversesqrt(max(dot(v, v), 0.00001));
}

float pow5(float f) {
    float f2 = f * f;
    return f2 * f2 * f;
}

vec3 surfaceNormal() {
    vec3 n = safeUnit(v_normal);
    if (u_surface.z != 0.0) {
        vec3 t = safeUnit(v_tangent.xyz - n * dot(n, v_tangent.xyz));
        vec3 b = cross(n, t) * v_tangent.w;
        vec3 detail = SAMPLE_2D(t_normal, v_uv).xyz * 2.0 - 1.0;
        n = safeUnit(n * detail.z + (t * detail.x + b * detail.y) * u_surface.z);
    }
    return gl_FrontFacing ? n : -n;
}

// Cook-Torrance with GGX, height-correlated Smith visibility and Schlick Fresnel.
vec3 directLight(vec3 n, vec3 v, vec3 l, vec3 diffuse, vec3 f0, float roughness) {
    float nl = max(dot(n, l), 0.0);
    float nv = max(dot(n, v), 0.001);
    vec3 h = safeUnit(v + l);
    float nh = clamp(dot(n, h), 0.0, 1.0);
    float vh = clamp(dot(v, h), 0.0, 1.0);
    float a = roughness * roughness;
    float a2 = a * a;
    // Rearranged GGX numerator/denominator keeps the peak bounded on mediump.
    float denom = nh * nh * a2 + (1.0 - nh * nh);
    float d = a / max(denom, 0.00001);
    float ggx = d * d * INV_PI;
    float smithV = nl * sqrt(nv * nv * (1.0 - a2) + a2);
    float smithL = nv * sqrt(nl * nl * (1.0 - a2) + a2);
    float visibility = 0.5 / max(smithV + smithL, 0.0001);
    vec3 f = f0 + (1.0 - f0) * pow5(1.0 - vh);
    return (1.0 - f) * diffuse * (nl * INV_PI) + f * ggx * (visibility * nl);
}

float shadowVisibility(float nl) {
    float texel = u_light.w;
    if (texel <= 0.0) return 1.0;
    vec3 edge = min(v_shadow, 1.0 - v_shadow);
    float border = min(min(edge.x, edge.y), edge.z);
    if (border <= 0.0) return 1.0;
    // Project the receiver plane to each texel center before comparing
    // depths. This avoids acne on steep surfaces without a large fixed bias.
    vec3 normal = v_light_normal;
    vec2 slope = 0.5 * normal.xy * sign(normal.z) / max(abs(normal.z), 0.00001);
    slope = clamp(slope, -3.0, 3.0);
    float depth = v_shadow.z - u_sun.w - (1.0 - nl) * texel * 0.25;
    vec2 grid = v_shadow.xy / texel;
    vec2 offset = vec2(0.5) - fract(grid);
    float sum = 0.0;
    float total = 0.0;
    for (int y = -1; y <= 1; y++) {
        for (int x = -1; x <= 1; x++) {
            vec2 dist = vec2(float(x), float(y)) + offset;
            vec2 weight = vec2(1.5) - abs(dist);
            vec2 delta = dist * texel;
            vec2 raw = SAMPLE_2D(t_shadow, v_shadow.xy + delta).rg;
            float comparison = step(depth + dot(slope, delta), dot(raw, vec2(1.0, 1.0 / 255.0)));
            sum += comparison * weight.x * weight.y;
            total += weight.x * weight.y;
        }
    }
    return mix(1.0, sum / total, smoothstep(0.0, 0.04, border));
}

vec3 displayColor(vec3 radiance) {
    vec3 x = clamp(radiance * u_ambient.w, 0.0, 64.0);
    vec3 mapped = (x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14);
    return pow(clamp(mapped, 0.0, 1.0), vec3(1.0 / 2.2));
}

void main() {
    vec4 base = clamp(v_color * SAMPLE_2D(t_base, v_uv), 0.0, 1.0);
    if (base.a < u_surface.w || (u_surface.w < -1.5 && base.a <= 0.0)) discard;
    float alpha = u_surface.w < -1.5 ? base.a : 1.0;
    vec3 emission = pow(SAMPLE_2D(t_emissive, v_uv).rgb, vec3(2.2)) * u_emission.rgb;
    vec3 color;
    if (u_emission.w > 0.5) {
        color = clamp(base.rgb + emission, 0.0, 1.0);
    } else {
        vec3 albedo = pow(base.rgb, vec3(2.2));
        vec2 mr = SAMPLE_2D(t_mr, v_uv).bg * u_surface.xy;
        float metal = clamp(mr.x, 0.0, 1.0);
        float rough = clamp(mr.y, 0.1, 1.0);
        vec3 n = surfaceNormal();
        vec3 v = safeUnit(v_view.xyz);
        vec3 f0 = mix(vec3(0.04), albedo, metal);
        vec3 diffuse = albedo * (1.0 - metal);
        float nv = clamp(dot(n, v), 0.0, 1.0);
        vec3 envF = f0 + (max(vec3(1.0 - rough), f0) - f0) * pow5(1.0 - nv);
        vec3 bounce = u_ambient.rgb * vec3(0.42, 0.34, 0.28);
        vec3 hemi = mix(bounce, u_ambient.rgb, n.y * 0.5 + 0.5);
        vec3 reflection = reflect(-v, n);
        vec3 sky = mix(bounce, u_ambient.rgb * 1.8, smoothstep(-0.25, 0.55, reflection.y));
        vec3 indirect = diffuse * (1.0 - envF) * hemi + envF * mix(sky, hemi, rough);
        vec3 radiance = indirect * SAMPLE_2D(t_occlusion, v_uv).r + emission;
        float nl = max(dot(n, u_sun.xyz), 0.0);
        if (nl > 0.0) {
            radiance += directLight(n, v, u_sun.xyz, diffuse, f0, rough) * u_light.rgb * shadowVisibility(nl);
        }
        for (int i = 0; i < 4; ++i) {
            if (u_lamps[i].w > 0.0) {
                vec3 delta = u_lamps[i].xyz - v_world;
                float d2 = dot(delta, delta);
                float r2 = d2 * u_lamps[i].w * u_lamps[i].w;
                if (r2 < 1.0) {
                    float falloff = 1.0 - r2 * r2;
                    vec3 light = u_powers[i].rgb * (falloff * falloff / max(d2, 0.01));
                    radiance += directLight(n, v, safeUnit(delta), diffuse, f0, rough) * light;
                }
            }
        }
        color = displayColor(radiance);
    }
    float fog = max(v_view.w, 0.0) * u_fog.w;
    fragColor = vec4(mix(u_fog.rgb, color, exp(-fog * fog)), alpha);
}
