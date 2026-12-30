#if __VERSION__ >= 130
in vec2 a_pos;
out vec2 v_uv;
#else
attribute vec2 a_pos;
varying vec2 v_uv;
#endif
void main() {
    gl_Position = vec4(a_pos, 0., 1.);
    v_uv = a_pos * .5 + .5;
}
