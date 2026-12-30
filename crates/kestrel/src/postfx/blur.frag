uniform vec4 u_axis;
void main() {
    vec2 d = u_axis.xy;
    vec3 rgb;
    if (u_axis.w > .5) {
        vec2 e = vec2(d.x, -d.y);
        rgb = .25 * (SAMPLE(u_scene,v_uv+d).rgb + SAMPLE(u_scene,v_uv-d).rgb
                    + SAMPLE(u_scene,v_uv+e).rgb + SAMPLE(u_scene,v_uv-e).rgb);
        float peak = max(rgb.r, max(rgb.g,rgb.b));
        rgb *= smoothstep(max(0.,u_axis.z-.13),u_axis.z+.12,peak);
    } else {
        // Bilinear filtering combines the taps of a nine-sample Gaussian.
        rgb = SAMPLE(u_scene,v_uv).rgb * .227027;
        rgb += (SAMPLE(u_scene,v_uv+1.384615*d).rgb + SAMPLE(u_scene,v_uv-1.384615*d).rgb)*.316216;
        rgb += (SAMPLE(u_scene,v_uv+3.230769*d).rgb + SAMPLE(u_scene,v_uv-3.230769*d).rgb)*.070270;
    }
    frag = vec4(rgb,1.);
}
