import QtQuick

// Finds the colour a cover would light a room with: its most vivid hue, at a
// lightness that reads on the dark page. Looked at once per cover, on a
// 16×16 copy.
Canvas {
    id: probe

    property string source
    property color fallback: Theme.accent
    property color tone: fallback
    property string loaded

    width: 16
    height: 16
    opacity: 0
    renderStrategy: Canvas.Immediate

    onSourceChanged: {
        if (loaded.length > 0 && loaded !== source)
            unloadImage(loaded);
        loaded = source;
        if (source.length === 0) {
            tone = fallback;
        } else if (isImageLoaded(source)) {
            requestPaint();
        } else {
            loadImage(source);
        }
    }
    onImageLoaded: requestPaint()

    onPaint: {
        if (source.length === 0 || !isImageLoaded(source))
            return;
        const ctx = getContext("2d");
        ctx.drawImage(source, 0, 0, width, height);
        const data = ctx.getImageData(0, 0, width, height).data;
        let r = 0, g = 0, b = 0, weight = 0;
        for (let i = 0; i < data.length; i += 4) {
            const max = Math.max(data[i], data[i + 1], data[i + 2]);
            const min = Math.min(data[i], data[i + 1], data[i + 2]);
            const saturation = max > 0 ? (max - min) / max : 0;
            // Vivid, bright pixels speak; greys and near-blacks do not.
            const value = max / 255;
            const w = saturation * saturation * saturation * value * value + 0.0005;
            r += data[i] * w;
            g += data[i + 1] * w;
            b += data[i + 2] * w;
            weight += w;
        }
        const picked = Qt.rgba(r / weight / 255, g / weight / 255, b / weight / 255, 1);
        if (picked.hslSaturation < 0.12) {
            tone = fallback;
            return;
        }
        tone = Qt.hsla(picked.hslHue, Math.max(0.78, Math.min(0.98, picked.hslSaturation * 1.4)), 0.67, 1);
    }
}
