#version 440
// The line of the track: a wave as far as it has played, then a flat faint
// line ending in a stop dot. The handle between them is drawn by QML.

layout(location = 0) in vec2 qt_TexCoord0;
layout(location = 0) out vec4 fragColor;

layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    float progress;
    float phase;
    float amp;        // of the wave, in pixels
    float thickness;
    float wavelength;
    float gap;        // left free either side of the handle
    vec2 size;
    vec4 tint;
    vec4 rest;
};

float segment(vec2 p, float from, float to, float y)
{
    vec2 q = vec2(p.x - clamp(p.x, from, to), p.y - y);
    return length(q);
}

void main()
{
    vec2 p = qt_TexCoord0 * size;
    float half_t = thickness * 0.5;
    float y0 = size.y * 0.5;
    float left = half_t + 1.0;
    float right = size.x - half_t - 1.0;
    float handle = mix(left, right, clamp(progress, 0.0, 1.0));

    // What has played.
    float end = handle - gap;
    float k = 6.28318 / wavelength;
    float a = amp * smoothstep(0.0, 10.0, p.x - left) * smoothstep(0.0, 12.0, end - p.x);
    float y = y0 + a * sin(k * p.x - phase);
    float slope = a * k * cos(k * p.x - phase);
    float d = abs(p.y - y) / sqrt(1.0 + slope * slope);
    float inside = step(left, p.x) * step(p.x, end);
    d = mix(min(length(p - vec2(left, y0)), length(p - vec2(end, y0))), d, inside);
    float played = (1.0 - smoothstep(half_t - 0.6, half_t + 0.6, d)) * step(left + 0.5, end);

    // What is left.
    float start = handle + gap;
    float remaining = (1.0 - smoothstep(half_t - 0.6, half_t + 0.6, segment(p, start, right, y0))) * step(start, right);
    float dot_ = 1.0 - smoothstep(half_t - 0.4, half_t + 0.8, length(p - vec2(right, y0)));

    vec4 colour = rest * remaining;
    colour = mix(colour, vec4(tint.rgb, 1.0) * tint.a, dot_);
    colour = mix(colour, vec4(tint.rgb, 1.0) * tint.a, played);
    fragColor = colour * qt_Opacity;
}
