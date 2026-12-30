#if __VERSION__ >= 130
#define VERTEX_IN in
#define TO_FRAGMENT out
#else
#define VERTEX_IN attribute
#define TO_FRAGMENT varying
#endif

VERTEX_IN vec3 a_position;
VERTEX_IN vec4 a_color;
VERTEX_IN vec2 a_uv;
VERTEX_IN vec3 a_mask;
uniform mat4 u_vp;
TO_FRAGMENT vec4 v_color;
TO_FRAGMENT vec2 v_uv;
TO_FRAGMENT vec3 v_mask;

void main() {
    v_color = a_color;
    v_uv = a_uv;
    v_mask = a_mask;
    gl_Position = u_vp * vec4(a_position, 1.0);
}
