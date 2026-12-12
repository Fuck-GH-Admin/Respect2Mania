/* Minimal playback-only shim. Keep C structs/ABI out of Rust. */
#define MINIAUDIO_IMPLEMENTATION
#include "miniaudio.h"
#include <stdlib.h>
#include <stdint.h>
#include <string.h>

typedef void (*r2m_audio_callback)(void*, int16_t*, size_t);
typedef struct {
    ma_context context;
    ma_device device;
    r2m_audio_callback callback;
    void* user;
} r2m_audio;

static void r2m_callback(ma_device* device, void* output, const void* input, ma_uint32 frames) {
    r2m_audio* audio = (r2m_audio*)device->pUserData;
    (void)input;
    if (output == NULL) return;
    if (audio == NULL || audio->callback == NULL) {
        memset(output, 0, (size_t)frames * device->playback.channels * sizeof(int16_t));
        return;
    }
    audio->callback(audio->user, (int16_t*)output, (size_t)frames);
}

/* Context/device init is explicit. Production never falls back to the null backend. */
int r2m_audio_open(r2m_audio** result, r2m_audio_callback callback, void* user, int null_probe, unsigned int channels, unsigned int sample_rate) {
    if (result == NULL || callback == NULL || user == NULL || channels < 1 || channels > 2 || sample_rate < 8000 || sample_rate > 192000) return MA_INVALID_ARGS;
    *result = NULL;
    r2m_audio* audio = (r2m_audio*)calloc(1, sizeof(*audio));
    if (audio == NULL) return MA_OUT_OF_MEMORY;
    audio->callback = callback;
    audio->user = user;

    ma_backend backends[2];
    ma_uint32 count = 0;
    if (null_probe) {
#ifdef R2M_ENABLE_NULL_PROBE
        backends[count++] = ma_backend_null;
#else
        free(audio);
        return MA_NOT_IMPLEMENTED;
#endif
    } else {
#ifdef _WIN32
        backends[count++] = ma_backend_wasapi;
#else
        backends[count++] = ma_backend_pulseaudio;
        backends[count++] = ma_backend_alsa;
#endif
    }
    ma_result status = ma_context_init(backends, count, NULL, &audio->context);
    if (status != MA_SUCCESS) { free(audio); return status; }
    ma_device_config config = ma_device_config_init(ma_device_type_playback);
    config.playback.format = ma_format_s16;
    config.playback.channels = channels;
    config.sampleRate = sample_rate;
    config.periodSizeInMilliseconds = 20;
    config.dataCallback = r2m_callback;
    config.pUserData = audio;
    status = ma_device_init(&audio->context, &config, &audio->device);
    if (status != MA_SUCCESS) {
        ma_context_uninit(&audio->context);
        free(audio);
        return status;
    }
    *result = audio;
    return MA_SUCCESS;
}
int r2m_audio_start(r2m_audio* audio) {
    if (!audio) return MA_INVALID_ARGS;
    return ma_device_start(&audio->device);
}
void r2m_audio_close(r2m_audio* audio) {
    if (!audio) return;
    /* ma_device_uninit waits for device callbacks to finish. */
    ma_device_uninit(&audio->device);
    ma_context_uninit(&audio->context);
    free(audio);
}
int r2m_audio_is_started(r2m_audio* audio) {
    return audio && ma_device_is_started(&audio->device);
}

uint64_t r2m_audio_to_stereo_44100(const int16_t* input, uint64_t input_frames,
                                  uint32_t channels, uint32_t rate,
                                  int16_t* output, uint64_t output_frames) {
    return ma_convert_frames(output, output_frames, ma_format_s16, 2, 44100,
                             input, input_frames, ma_format_s16, channels, rate);
}
