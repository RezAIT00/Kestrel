#if __VERSION__ >= 130
#define VERTEX_IN in
#define TO_FRAGMENT out
#else
#define VERTEX_IN attribute
#define TO_FRAGMENT varying
#endif

// Four vertex and four instance attributes, including per-instance tint.
VERTEX_IN vec4 a_position_u;
VERTEX_IN vec4 a_normal_v;
VERTEX_IN vec4 a_color;
VERTEX_IN vec4 a_tangent;
#ifdef INSTANCED
VERTEX_IN vec4 a_row0;
VERTEX_IN vec4 a_row1;
VERTEX_IN vec4 a_row2;
VERTEX_IN vec4 a_tint;
#else
uniform vec4 a_row0;
uniform vec4 a_row1;
uniform vec4 a_row2;
uniform vec4 a_tint;
#endif

uniform mat4 u_view_proj;
uniform vec4 u_uv;
TO_FRAGMENT vec2 v_uv;
TO_FRAGMENT vec4 v_color;

#ifndef SHADOW_PASS
uniform mat4 u_light_proj;
uniform vec4 u_eye;
uniform vec4 u_to_eye;
TO_FRAGMENT vec3 v_world;
TO_FRAGMENT vec4 v_view;
TO_FRAGMENT vec3 v_normal;
TO_FRAGMENT vec4 v_tangent;
TO_FRAGMENT vec3 v_shadow;
TO_FRAGMENT vec3 v_light_normal;

vec3 unitOr(vec3 value, vec3 fallback) {
    float l2 = dot(value, value);
    if (l2 > 0.0) return value * inversesqrt(l2);
    return fallback;
}
#endif

void main() {
    vec4 pos = vec4(a_position_u.xyz, 1.0);
    vec4 world = vec4(dot(a_row0, pos), dot(a_row1, pos), dot(a_row2, pos), 1.0);
    gl_Position = u_view_proj * world;
    v_uv = vec2(a_position_u.w, a_normal_v.w) * u_uv.xy + u_uv.zw;
    v_color = a_color * a_tint;
#ifndef SHADOW_PASS
    v_world = world.xyz;
    vec3 view = u_eye.xyz - world.xyz;
    v_view = vec4(mix(view, u_to_eye.xyz, u_eye.w), dot(view, u_to_eye.xyz));
    v_shadow = (u_light_proj * world).xyz * 0.5 + 0.5;

    // Cofactors implement inverse transpose, including mirrored transforms.
    vec3 x = a_row0.xyz, y = a_row1.xyz, z = a_row2.xyz;
    vec3 cx = cross(y, z), cy = cross(z, x), cz = cross(x, y);
    float handedness = sign(dot(x, cx));
    vec3 n = vec3(dot(cx, a_normal_v.xyz), dot(cy, a_normal_v.xyz), dot(cz, a_normal_v.xyz));
    v_normal = unitOr(n * handedness, vec3(0.0, 1.0, 0.0));
    // The light volume has twice the depth of its width. Undo this scale
    // and the GL depth sign to express the geometric normal in light space.
    v_light_normal = (u_light_proj * vec4(v_normal, 0.0)).xyz * vec3(1.0, 1.0, -2.0);
    vec3 t = a_tangent.xyz;
    vec3 tangent = vec3(dot(x, t), dot(y, t), dot(z, t));
    v_tangent = vec4(unitOr(tangent, vec3(1.0, 0.0, 0.0)), a_tangent.w * handedness);
#endif
}
