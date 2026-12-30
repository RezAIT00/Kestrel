#ifdef GL_ES
#ifdef GL_FRAGMENT_PRECISION_HIGH
precision highp float;
#else
precision mediump float;
#endif
#endif

// Share the shading equations between core GL, legacy GL and WebGL 1.
#if __VERSION__ >= 130
#define FROM_VERTEX in
#define SAMPLE_2D texture
out vec4 fragColor;
#else
#define FROM_VERTEX varying
#define SAMPLE_2D texture2D
#define fragColor gl_FragColor
#endif
