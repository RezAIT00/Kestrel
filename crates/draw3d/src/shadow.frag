FROM_VERTEX vec2 v_uv;
FROM_VERTEX vec4 v_color;
uniform sampler2D t_base;
uniform float u_cutoff;

void main() {
    if (u_cutoff >= 0.0 && SAMPLE_2D(t_base, v_uv).a * v_color.a < u_cutoff) discard;
    // Two base-255 digits avoid large multipliers on mediump hardware.
    // RGBA8 clear white decodes to a value beyond the far plane.
    float z = gl_FragCoord.z * 255.0;
    fragColor = vec4(floor(z) / 255.0, fract(z), 0.0, 1.0);
}
