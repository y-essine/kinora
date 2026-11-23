#version 440
// A record: grooves, the light lying on them, the smooth ring around the label.
// Nothing here turns: a record's grooves look the same at every angle.

layout(location = 0) in vec2 qt_TexCoord0;
layout(location = 0) out vec4 fragColor;

layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    float label;    // the label's radius, in parts of the record's
    float sheen;
    vec2 size;
    vec4 tint;
};

void main()
{
    vec2 p = (qt_TexCoord0 - 0.5) * 2.0;
    float r = length(p);
    float px = 2.0 / max(size.x, 1.0);
    float disc = 1.0 - smoothstep(1.0 - px * 1.5, 1.0, r);
    float angle = atan(p.y, p.x);

    float grooved = smoothstep(label + 0.07, label + 0.085, r) * (1.0 - smoothstep(0.95, 0.962, r));
    float period = max(px * 3.2, 0.011);
    float groove = 0.5 + 0.5 * sin(r / period * 6.28318);
    float coarse = 0.5 + 0.5 * sin(r * 61.0 + 1.3);

    vec3 base = vec3(0.036, 0.037, 0.043);
    vec3 colour = base + grooved * (groove * 0.02 + coarse * 0.008);

    // The quiet gaps between songs.
    float gap = (1.0 - smoothstep(0.0, 0.007, abs(r - 0.6))) + (1.0 - smoothstep(0.0, 0.007, abs(r - 0.79)));
    colour = mix(colour, base * 0.55, clamp(gap, 0.0, 1.0) * grooved);

    // Light from the upper left lies across the grooves as two opposite fans.
    float fan = pow(abs(cos(angle + 0.72)), 14.0);
    float thin = pow(abs(cos(angle - 0.55)), 70.0) * 0.4;
    vec3 light = mix(vec3(1.0), tint.rgb, 0.5);
    colour += light * (fan + thin) * grooved * (0.5 + 0.5 * groove) * 0.3 * sheen;

    // The lip of the record and the edge of the smooth ring catch it too.
    colour += vec3(0.09) * smoothstep(0.962, 0.985, r) * (0.35 + 0.65 * fan);
    colour += vec3(0.05) * (1.0 - smoothstep(0.0, 0.012, abs(r - (label + 0.075)))) * (0.3 + 0.7 * fan);

    fragColor = vec4(colour, 1.0) * disc * qt_Opacity;
}
