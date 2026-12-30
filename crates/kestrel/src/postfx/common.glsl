#ifdef GL_ES
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
#endif
#if __VERSION__ >= 130
in vec2 v_uv;
#define SAMPLE texture
out vec4 frag;
#else
varying vec2 v_uv;
#define SAMPLE texture2D
#define frag gl_FragColor
#endif
uniform sampler2D u_scene;
