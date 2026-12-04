// A C interface to Signalsmith Stretch (vendor/, MIT) for `src/ffi.rs`: the default preset with
// the library's split computation, which spreads each periodic analysis and synthesis step over
// the interval before it is needed (one interval more output latency; M10, ADR 0038).
//
// Buffers are interleaved; every call is real-time safe once constructed (the library
// allocates only in `configure`, and in a vector of spectral peaks that the Rust side warms up).

#include <cstddef>

#include "signalsmith-stretch.h"

namespace {

// Channel-major access to an interleaved buffer, as the library's templates expect.
struct Interleaved {
    float *data;
    int channels;

    struct Channel {
        float *data;
        int channel;
        int stride;
        float &operator[](std::size_t i) const { return data[i * stride + channel]; }
    };

    Channel operator[](int channel) const { return Channel{data, channel, channels}; }
};

}  // namespace

struct dj_stretch {
    signalsmith::stretch::SignalsmithStretch<float> inner;
    int channels;
};

extern "C" {

dj_stretch *dj_stretch_new(int channels, float sample_rate, bool split) {
    auto *s = new dj_stretch;
    s->channels = channels;
    s->inner.presetDefault(channels, sample_rate, split);
    return s;
}

void dj_stretch_free(dj_stretch *s) { delete s; }

void dj_stretch_reset(dj_stretch *s) { s->inner.reset(); }

int dj_stretch_input_latency(const dj_stretch *s) { return s->inner.inputLatency(); }

int dj_stretch_output_latency(const dj_stretch *s) { return s->inner.outputLatency(); }

int dj_stretch_interval(const dj_stretch *s) { return s->inner.intervalSamples(); }

void dj_stretch_set_transpose_semitones(dj_stretch *s, float semitones) {
    s->inner.setTransposeSemitones(semitones);
}

void dj_stretch_seek(dj_stretch *s, const float *input, int frames, double rate) {
    // Read only: the library reads its inputs through the same accessor as its outputs.
    s->inner.seek(Interleaved{const_cast<float *>(input), s->channels}, frames, rate);
}

void dj_stretch_process(dj_stretch *s, const float *input, int in_frames, float *output,
                        int out_frames) {
    s->inner.process(Interleaved{const_cast<float *>(input), s->channels}, in_frames,
                     Interleaved{output, s->channels}, out_frames);
}

}  // extern "C"
