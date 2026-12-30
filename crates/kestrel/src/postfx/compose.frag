uniform sampler2D u_glow;
uniform vec4 u_size;
uniform vec4 u_grade;
uniform vec4 u_lens;
void main() {
    vec2 uv = v_uv;
    if (u_lens.z > 1.) {
        uv = (floor(uv*u_size.xy/u_lens.z)+.5)*u_lens.z*u_size.zw;
    }
    vec2 radial = 2.*uv-1.;
    vec3 rgb = SAMPLE(u_scene,uv).rgb;
    if (u_lens.y > .0) {
        vec2 shift = u_size.zw * radial * dot(radial,radial) * u_lens.y;
        rgb.r = SAMPLE(u_scene,uv+shift).r;
        rgb.b = SAMPLE(u_scene,uv-shift).b;
    }
    if (u_grade.x > .0) {
        vec3 glow = SAMPLE(u_glow,uv).rgb * u_grade.x;
        rgb += glow * (1.-rgb);
    }
    rgb *= sqrt(u_grade.y);
    float luma = dot(rgb,vec3(.2126,.7152,.0722));
    rgb = mix(vec3(luma),rgb,u_grade.z);
    rgb = (rgb-.5)*u_grade.w+.5;
    rgb *= 1.-u_lens.x*smoothstep(.24,1.92,dot(radial,radial));
    frag = vec4(clamp(rgb,0.,1.),1.);
}
