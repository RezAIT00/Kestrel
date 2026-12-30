FROM_VERTEX vec4 v_color;
FROM_VERTEX vec2 v_uv;
FROM_VERTEX vec3 v_mask;
uniform sampler2D u_texture;

void main() {
    vec4 tint = SAMPLE_2D(u_texture, v_uv) * v_color;
    if (v_mask.z > 0.0) {
        float r = length(v_mask.xy);
        tint.a *= 1.0 - smoothstep(1.0 - max(v_mask.z, 0.002), 1.0, r);
    }
    if (tint.a < 0.001) discard;
    fragColor = tint;
}
