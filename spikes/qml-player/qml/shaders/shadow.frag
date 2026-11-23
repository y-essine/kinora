#version 440
// The soft shadow of a rounded box, without blurring anything.

layout(location = 0) in vec2 qt_TexCoord0;
layout(location = 0) out vec4 fragColor;

layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    float radius;
    float spread;   // how far the shadow reaches, in pixels
    vec2 size;      // of this item
    vec2 box;       // of what casts the shadow
    vec2 shift;
    vec4 tint;
};

void main()
{
    vec2 p = (qt_TexCoord0 - 0.5) * size - shift;
    float r = min(radius, min(box.x, box.y) * 0.5);
    vec2 q = abs(p) - box * 0.5 + r;
    float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - r;
    float a = 1.0 - smoothstep(-spread * 0.35, spread, d);
    fragColor = tint * (a * a * qt_Opacity);
}
