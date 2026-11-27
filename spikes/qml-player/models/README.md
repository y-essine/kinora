# Models kept in the binary

## `singing-voice.onnx`, `singing-voice.norm`

The singing voice detector of Jan Schlüter and Thomas Grill ("Exploring Data
Augmentation for Improved Singing Voice Detection with Neural Networks",
ISMIR 2015), with the weights trained on the Jamendo dataset that its author
published at <https://github.com/f0k/singing_horse> (`model/jamendo`).

- `singing-voice.onnx` is that network unchanged, written as convolutions
  only so that it reads a whole spectrogram in one pass: one answer every
  nine frames (7.8 a second), each from the 115 frames around it.
- `singing-voice.norm` holds the mean, then the standard deviation, of each
  of the 80 mel bands over the training set (160 little-endian `f32`), from
  the same repository's `std_mean.h5`.

`src/vocal.rs` computes the spectrogram and runs the network.

Code and weights are under the MIT licence:

```
MIT License

Copyright (c) 2017 Jan Schlüter

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```
