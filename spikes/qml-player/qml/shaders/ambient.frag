#version 440
// The light of the stage: the artwork's own colours as soft patches, strongest
// behind the record and gone by the edges. Two pictures blend during a mix.

layout(location = 0) in vec2 qt_TexCoord0;
layout(location = 0) out vec4 fragColor;

layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    float blend;
    float time;      // 0..2π, only moving while music plays
    float readyA;
    float readyB;
    float strength;
    float reach;     // the glow's radius, in pixels
    vec2 size;
    vec2 lamp;       // where the light is, in pixels
    vec2 cellsA;     // the tiny pictures' sizes, in texels
    vec2 cellsB;
    vec4 tintA;
    vec4 tintB;
    vec4 base;
    float glass;     // the window's opacity away from the light (1: solid)
};

layout(binding = 1) uniform sampler2D sourceA;
layout(binding = 2) uniform sampler2D sourceB;

// A tiny picture read through a cubic B-spline (four taps), so stretching it
// over the window gives soft patches instead of a grid.
vec3 soft(sampler2D source, vec2 uv, vec2 cells)
{
    vec2 texture_size = max(cells, vec2(1.0));
    vec2 st = uv * texture_size - 0.5;
    vec2 i = floor(st);
    vec2 f = st - i;
    vec2 w0 = (1.0 - f) * (1.0 - f) * (1.0 - f) / 6.0;
    vec2 w1 = (4.0 - 6.0 * f * f + 3.0 * f * f * f) / 6.0;
    vec2 w3 = f * f * f / 6.0;
    vec2 w2 = 1.0 - w0 - w1 - w3;
    vec2 g0 = w0 + w1;
    vec2 g1 = w2 + w3;
    vec2 h0 = (i - 0.5 + w1 / g0) / texture_size;
    vec2 h1 = (i + 1.5 + w3 / g1) / texture_size;
    return g0.y * (g0.x * texture(source, vec2(h0.x, h0.y)).rgb + g1.x * texture(source, vec2(h1.x, h0.y)).rgb)
         + g1.y * (g0.x * texture(source, vec2(h0.x, h1.y)).rgb + g1.x * texture(source, vec2(h1.x, h1.y)).rgb);
}

float hash(vec2 p)
{
    vec3 q = fract(vec3(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

void main()
{
    vec2 uv = qt_TexCoord0;
    vec2 p = uv * size;

    // The patches drift a little while music plays.
    vec2 drift = 0.035 * vec2(sin(time + uv.y * 3.1), cos(time * 2.0 + uv.x * 2.3));
    vec2 at = clamp(0.5 + (uv - 0.5) * 0.7 + drift, 0.03, 0.97);
    vec3 a = mix(tintA.rgb * 0.8, soft(sourceA, at, cellsA), readyA);
    vec3 b = mix(tintB.rgb * 0.8, soft(sourceB, at, cellsB), readyB);
    vec3 colour = mix(a, b, blend);
    float grey = dot(colour, vec3(0.299, 0.587, 0.114));
    colour = max(mix(vec3(grey), colour, 1.3), 0.0);

    float d = length((p - lamp) / max(reach, 1.0));
    float glow = exp(-d * d * 0.9);
    float breath = 1.0 + 0.05 * sin(time * 3.0);
    float fall = 1.0 - smoothstep(0.35, 1.0, uv.y) * 0.75;
    vec3 lit = base.rgb + colour * (0.07 * fall + 0.36 * glow * breath) * strength;

    // Edges fall off, and a grain finer than one step of colour hides banding.
    vec2 c = uv - 0.5;
    lit *= 1.0 - 0.35 * smoothstep(0.3, 0.85, length(c));
    lit += (hash(p) - 0.5) / 160.0;

    // A see-through window: the desktop shows at the edges, the light behind the record stays.
    float alpha = glass + (1.0 - glass) * clamp(glow * 0.85 * strength, 0.0, 1.0);
    fragColor = vec4(lit * alpha, alpha) * qt_Opacity;
}
