#version 440
// A picture with rounded corners, or two of them blending into each other.

layout(location = 0) in vec2 qt_TexCoord0;
layout(location = 0) out vec4 fragColor;

layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    float blend;    // 0 shows A, 1 shows B
    float radius;   // of the corners, in pixels
    float readyA;
    float readyB;
    float aspectA;  // width / height of the pictures
    float aspectB;
    float wipe;     // 1: B comes in as a soft diagonal sweep; 0: a plain mix
    vec2 size;      // of the item, in pixels
    vec4 empty;     // what shows without a picture
};

layout(binding = 1) uniform sampler2D sourceA;
layout(binding = 2) uniform sampler2D sourceB;

vec2 cropped(vec2 uv, float aspect)
{
    float r = aspect / (size.x / max(size.y, 1.0));
    if (r > 1.0)
        uv.x = (uv.x - 0.5) / r + 0.5;
    else
        uv.y = (uv.y - 0.5) * r + 0.5;
    return uv;
}

void main()
{
    vec2 uv = qt_TexCoord0;
    vec3 blank = empty.rgb * (1.08 - 0.3 * uv.y);
    vec3 a = mix(blank, texture(sourceA, cropped(uv, aspectA)).rgb, readyA);
    vec3 b = mix(blank, texture(sourceB, cropped(uv, aspectB)).rgb, readyB);

    float along = uv.x * 0.62 + (1.0 - uv.y) * 0.38;
    float swept = smoothstep(along - 0.32, along + 0.32, blend * 1.64 - 0.32);
    float t = mix(blend, swept, wipe);
    vec3 colour = mix(a, b, t);
    // A little light where the two meet, so the sweep reads as one move.
    colour += wipe * 0.10 * (1.0 - abs(swept * 2.0 - 1.0)) * step(0.001, blend) * step(blend, 0.999);

    vec2 p = (uv - 0.5) * size;
    vec2 q = abs(p) - size * 0.5 + radius;
    float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
    float alpha = 1.0 - smoothstep(-0.75, 0.75, d);
    // A hairline of light just inside the edge.
    colour += 0.07 * smoothstep(-1.9, -0.9, d);

    fragColor = vec4(colour, 1.0) * alpha * qt_Opacity;
}
