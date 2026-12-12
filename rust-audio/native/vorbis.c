/* Use only the pinned stb_vorbis memory pull interface, not miniaudio decoders. */
#define STB_VORBIS_NO_STDIO
#define STB_VORBIS_NO_PUSHDATA_API
#define STB_VORBIS_MAX_CHANNELS 2
#include "extras/stb_vorbis.c"
#include <stdint.h>
#include <limits.h>

void* r2m_vorbis_open(const uint8_t* data, int size, unsigned int* channels, unsigned int* rate, int* error) {
    if (!data || size <= 0 || !channels || !rate || !error) return NULL;
    stb_vorbis* decoder = stb_vorbis_open_memory(data, size, error, NULL);
    if (!decoder) return NULL;
    stb_vorbis_info info = stb_vorbis_get_info(decoder);
    if (info.channels < 1 || info.channels > 2 || info.sample_rate < 8000 || info.sample_rate > 192000) {
        *error = VORBIS_feature_not_supported;
        stb_vorbis_close(decoder);
        return NULL;
    }
    *channels = (unsigned int)info.channels;
    *rate = info.sample_rate;
    return decoder;
}
int r2m_vorbis_read(void* handle, int channels, int16_t* pcm, int samples) {
    if (!handle || !pcm || samples <= 0 || channels < 1 || channels > 2) return -VORBIS_invalid_api_mixing;
    stb_vorbis* decoder = (stb_vorbis*)handle;
    int frames = stb_vorbis_get_samples_short_interleaved(decoder, channels, pcm, samples);
    int error = stb_vorbis_get_error(decoder);
    if (error != VORBIS__no_error) return -error;
    return frames;
}
void r2m_vorbis_close(void* handle) {
    if (handle) stb_vorbis_close((stb_vorbis*)handle);
}
