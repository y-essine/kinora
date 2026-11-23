#version 440
// A deck's waveform, drawn from the picture `src/waveform.rs` makes of its
// track: 1024 bins a row, two rows a bin row (bands, then peak and "known"),
// after two rows that hold the whole track in 1024 columns.
//
// kind 0: the scrolling lane. Bins and beats are placed by `lane` and `beat`,
//         which Rust works out per frame (`Lane::uniforms`), so what is drawn
//         here is what its tests measure.
// kind 1: the whole track in one strip.
// kind 2: the two decks' beats facing each other: deck A's in the upper
//         half (`lane`), deck B's in the lower (`beat`).

layout(location = 0) in vec2 qt_TexCoord0;
layout(location = 0) out vec4 fragColor;

layout(std140, binding = 0) uniform buf {
    mat4 qt_Matrix;
    float qt_Opacity;
    float kind;
    float radius;
    float level;      // how much of the deck is heard, 0..1
    float ready;      // the picture is loaded
    float played;     // kind 1: the share that has played
    vec2 size;
    vec2 sheet;       // the picture's size
    vec4 lane;        // first bin, its rest, bins per pixel, the grid's weight
    vec4 beat;        // beat at the left edge, beats per pixel, track start x, track end x
    vec4 marks;       // entry x, fade from x, fade to x, playhead x
    vec4 kick;
    vec4 body;
    vec4 air;
    vec4 tint;
    vec4 other;       // kind 2: deck B's colour
};

layout(binding = 1) uniform sampler2D source;

const vec3 GROUND = vec3(0.043, 0.047, 0.059);
const float ROW = 1024.0;

// Bands (rgb) of bin `index`; `peak` gets its peak and whether it is known.
vec3 bin(float index, out vec2 peak)
{
    float rows = (sheet.y - 2.0) * 0.5;
    if (ready < 0.5 || index < 0.0 || index >= rows * ROW) {
        peak = vec2(0.0);
        return vec3(0.0);
    }
    float row = floor(index / ROW);
    float column = index - row * ROW;
    float u = (column + 0.5) / ROW;
    peak = texture(source, vec2(u, (3.5 + 2.0 * row) / sheet.y)).rg;
    return texture(source, vec2(u, (2.5 + 2.0 * row) / sheet.y)).rgb;
}

float corners(vec2 p)
{
    vec2 q = abs(p - size * 0.5) - size * 0.5 + radius;
    float d = length(max(q, 0.0)) + min(max(q.x, q.y), 0.0) - radius;
    return 1.0 - smoothstep(-0.5, 0.5, d);
}

float line(float distance, float width)
{
    return 1.0 - smoothstep(width * 0.5 - 0.5, width * 0.5 + 0.5, distance);
}

// How near `x` is to a beat (x: the line, y: 1 on every fourth beat).
vec2 beats(float x, float first, float per_pixel, float width)
{
    if (per_pixel <= 0.0)
        return vec2(0.0);
    float at = first + x * per_pixel;
    float nearest = floor(at + 0.5);
    float strong = step(mod(nearest + 0.5, 4.0), 1.0);
    return vec2(line(abs(at - nearest) / per_pixel, width + strong), strong);
}

vec3 scrolling(vec2 p)
{
    float mid = size.y * 0.5;
    float tall = mid - 7.0;
    vec3 c = GROUND;
    float inside = step(beat.z, p.x) * step(p.x, beat.w);

    // The fade, planned or running: a lit stretch of the lane.
    float fading = step(marks.y, p.x) * step(p.x, marks.z) * inside;
    c += tint.rgb * 0.055 * fading;

    // The beats, behind the audio.
    vec2 tick = beats(p.x, beat.x, beat.y, 1.0) * inside;
    c = mix(c, vec3(1.0), tick.x * mix(0.10, 0.30, tick.y) * lane.w);

    // The audio: the bin under the pixel and its neighbour.
    float at = lane.y + p.x * lane.z;
    float whole = floor(at);
    vec2 peak_a, peak_b;
    vec3 a = bin(lane.x + whole, peak_a);
    vec3 b = bin(lane.x + whole + 1.0, peak_b);
    float between = at - whole;
    vec3 bands = lane.z > 1.0 ? max(a, b) : mix(a, b, between);
    vec2 peak = lane.z > 1.0 ? max(peak_a, peak_b) : mix(peak_a, peak_b, between);
    float known = step(0.5, max(peak_a.y, peak_b.y)) * inside;
    float d = abs(p.y - mid);
    c = mix(c, body.rgb, 0.20 * clamp(peak.x * tall - d + 0.5, 0.0, 1.0) * known);
    c = mix(c, kick.rgb, clamp(max(bands.r * tall, 0.6) - d + 0.5, 0.0, 1.0) * known);
    c = mix(c, body.rgb, clamp(bands.g * tall * 0.7 - d + 0.5, 0.0, 1.0) * known);
    c = mix(c, air.rgb, clamp(bands.b * tall * 0.38 - d + 0.5, 0.0, 1.0) * known);
    // Not decoded (yet): a dotted centre line.
    c = mix(c, vec3(1.0), 0.16 * line(d, 1.0) * step(mod(p.x, 6.0), 2.0) * (1.0 - known) * inside);

    // Past the playhead it is behind us; an unheard deck is dimmer.
    c = mix(c, GROUND, 0.34 * step(p.x, marks.w));
    c *= mix(0.70, 1.0, level);
    // Outside the track there is nothing.
    c = mix(GROUND * 0.55, c, inside);

    // The beats again at both edges, over the audio.
    float edge = min(p.y, size.y - p.y);
    float reach = mix(5.0, 11.0, tick.y);
    c = mix(c, mix(vec3(1.0), tint.rgb, tick.y), tick.x * step(edge, reach) * mix(0.55, 0.95, tick.y) * lane.w);

    // The ends of the fade, and where the track comes in.
    float ends = max(line(abs(p.x - marks.y), 1.0), line(abs(p.x - marks.z), 1.0)) * step(mod(p.y, 6.0), 3.0);
    c = mix(c, tint.rgb, ends * 0.8 * inside);
    c = mix(c, vec3(0.36, 0.80, 1.0), line(abs(p.x - marks.x), 2.0) * 0.95);
    return c;
}

vec3 whole_track(vec2 p)
{
    float mid = size.y * 0.5;
    float u = (floor(clamp(qt_TexCoord0.x, 0.0, 0.9999) * ROW) + 0.5) / ROW;
    vec3 bands = vec3(0.0);
    vec2 peak = vec2(0.0);
    if (ready > 0.5) {
        bands = texture(source, vec2(u, 0.5 / sheet.y)).rgb;
        peak = texture(source, vec2(u, 1.5 / sheet.y)).rg;
    }
    float known = step(0.5, peak.y);
    float d = abs(p.y - mid);
    float tall = mid - 1.0;
    float done = step(qt_TexCoord0.x, played);
    vec3 c = GROUND;
    c = mix(c, tint.rgb, clamp(max(max(peak.x, bands.r) * tall, 0.6) - d + 0.5, 0.0, 1.0) * known * mix(0.62, 0.26, done));
    c = mix(c, mix(tint.rgb, vec3(1.0), 0.45), clamp(bands.g * tall * 0.55 - d + 0.5, 0.0, 1.0) * known * mix(0.9, 0.3, done));
    c = mix(c, vec3(1.0), 0.14 * line(d, 1.0) * (1.0 - known));
    return c;
}

vec3 facing(vec2 p)
{
    float mid = size.y * 0.5;
    vec3 c = GROUND;
    vec2 up = beats(p.x, lane.x, lane.y, 2.0);
    vec2 down = beats(p.x, beat.x, beat.y, 2.0);
    // Each deck's beats reach from its own side to the middle, the fourth
    // ones a little past it: beats that are heard together form one line.
    float top = step(p.y, mid + up.y * 2.0) * step(mix(5.0, 1.0, up.y), p.y);
    float bottom = step(mid - down.y * 2.0, p.y) * step(p.y, size.y - mix(5.0, 1.0, down.y));
    c = mix(c, tint.rgb, up.x * top * mix(0.62, 1.0, up.y) * lane.z);
    c = mix(c, other.rgb, down.x * bottom * mix(0.62, 1.0, down.y) * beat.z);
    return c;
}

void main()
{
    vec2 p = qt_TexCoord0 * size;
    vec3 c = kind < 0.5 ? scrolling(p) : (kind < 1.5 ? whole_track(p) : facing(p));
    fragColor = vec4(c, 1.0) * corners(p) * qt_Opacity;
}
