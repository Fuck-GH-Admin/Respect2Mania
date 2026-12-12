/* A memory-only reader for the two video containers used by the game. */
#include <errno.h>
#include <math.h>
#include <stdio.h>
#include <string.h>
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/imgutils.h>
#include <libavutil/mem.h>
#include <libswscale/swscale.h>

#define R2M_MAX_PIXELS (4096 * 2160)

typedef struct {
    const uint8_t *input;
    int64_t size;
    int64_t offset;
    AVIOContext *io;
    AVFormatContext *format;
    AVCodecContext *codec;
    AVPacket *packet;
    AVFrame *next;
    AVFrame *current;
    struct SwsContext *scale;
    uint8_t *pixels[4];
    int lines[4];
    int width;
    int height;
    int stream;
    int64_t first_pts;
    double ms_per_tick;
    double position;
    double current_pts;
    int has_position;
    int have_next;
    int drained;
} R2mVideo;

static int read_bytes(void *opaque, uint8_t *buffer, int requested) {
    R2mVideo *video = opaque;
    int64_t left = video->size - video->offset;
    if (left == 0) return AVERROR_EOF;
    if (requested <= 0) return AVERROR(EINVAL);
    int count = left < requested ? (int)left : requested;
    memcpy(buffer, video->input + video->offset, count);
    video->offset += count;
    return count;
}

static int64_t seek_bytes(void *opaque, int64_t offset, int whence) {
    R2mVideo *video = opaque;
    int64_t base;
    switch (whence & ~AVSEEK_FORCE) {
        case AVSEEK_SIZE: return video->size;
        case SEEK_SET: base = 0; break;
        case SEEK_CUR: base = video->offset; break;
        case SEEK_END: base = video->size; break;
        default: return AVERROR(EINVAL);
    }
    if (offset < -base || offset > video->size - base) return AVERROR(EINVAL);
    video->offset = base + offset;
    return video->offset;
}

static int reject_external_io(AVFormatContext *format, AVIOContext **io,
                              const char *url, int flags, AVDictionary **options) {
    (void)format; (void)io; (void)url; (void)flags; (void)options;
    return AVERROR(EPERM);
}

void r2m_video_close(R2mVideo *video) {
    if (!video) return;
    sws_freeContext(video->scale);
    av_freep(&video->pixels[0]);
    av_frame_free(&video->current);
    av_frame_free(&video->next);
    av_packet_free(&video->packet);
    avcodec_free_context(&video->codec);
    avformat_close_input(&video->format);
    if (video->io) av_freep(&video->io->buffer);
    avio_context_free(&video->io);
    av_free(video);
}

R2mVideo *r2m_video_open(const uint8_t *data, int64_t size, int webm,
                        double *duration_ms, int *error) {
    R2mVideo *video = av_mallocz(sizeof(*video));
    *error = AVERROR(ENOMEM);
    if (!video) return NULL;
    video->input = data;
    video->size = size;
    video->format = avformat_alloc_context();
    video->packet = av_packet_alloc();
    video->current = av_frame_alloc();
    video->next = av_frame_alloc();
    if (!video->format || !video->packet || !video->current || !video->next) goto fail;

    uint8_t *buffer = av_malloc(32768);
    if (!buffer) goto fail;
    video->io = avio_alloc_context(buffer, 32768, 0, video, read_bytes, NULL, seek_bytes);
    if (!video->io) {
        av_free(buffer);
        goto fail;
    }
    video->format->pb = video->io;
    video->format->flags |= AVFMT_FLAG_CUSTOM_IO;
    video->format->io_open = reject_external_io;
    const AVInputFormat *demuxer = av_find_input_format(webm ? "matroska" : "mov");
    *error = AVERROR_DEMUXER_NOT_FOUND;
    if (!demuxer) goto fail;
    *error = avformat_open_input(&video->format, NULL, demuxer, NULL);
    if (*error < 0) goto fail;
    *error = avformat_find_stream_info(video->format, NULL);
    if (*error < 0) goto fail;
    const AVCodec *decoder = NULL;
    video->stream = av_find_best_stream(video->format, AVMEDIA_TYPE_VIDEO, -1, -1, &decoder, 0);
    *error = video->stream;
    if (*error < 0) goto fail;
    const AVStream *stream = video->format->streams[video->stream];
    *error = AVERROR_INVALIDDATA;
    if (!decoder || decoder->id != (webm ? AV_CODEC_ID_VP8 : AV_CODEC_ID_H264)) goto fail;
    video->first_pts = stream->start_time == AV_NOPTS_VALUE ? 0 : stream->start_time;
    video->ms_per_tick = av_q2d(stream->time_base) * 1000.0;
    *duration_ms = stream->duration > 0 ? stream->duration * video->ms_per_tick
        : video->format->duration / (AV_TIME_BASE / 1000.0);
    if (!isfinite(video->ms_per_tick) || video->ms_per_tick <= 0.0 ||
        !isfinite(*duration_ms) || *duration_ms <= 0.0) goto fail;

    video->codec = avcodec_alloc_context3(decoder);
    *error = AVERROR(ENOMEM);
    if (!video->codec) goto fail;
    *error = avcodec_parameters_to_context(video->codec, stream->codecpar);
    if (*error < 0) goto fail;
    video->codec->max_pixels = R2M_MAX_PIXELS;
    video->codec->thread_count = 2;
    *error = avcodec_open2(video->codec, decoder, NULL);
    if (*error < 0) goto fail;
    return video;
fail:
    r2m_video_close(video);
    return NULL;
}

static int read_frame(R2mVideo *video) {
    for (;;) {
        int code = avcodec_receive_frame(video->codec, video->next);
        if (code >= 0) return 1;
        if (code == AVERROR_EOF) return 0;
        if (code != AVERROR(EAGAIN)) return code;
        if (video->drained) return 0;
        do {
            av_packet_unref(video->packet);
            code = av_read_frame(video->format, video->packet);
        } while (code >= 0 && video->packet->stream_index != video->stream);
        if (code == AVERROR_EOF) {
            video->drained = 1;
            code = avcodec_send_packet(video->codec, NULL);
        } else if (code >= 0) {
            code = avcodec_send_packet(video->codec, video->packet);
            av_packet_unref(video->packet);
        }
        if (code < 0) return code;
    }
}

static int convert_frame(R2mVideo *video) {
    const AVFrame *frame = video->current;
    if (frame->width <= 0 || frame->height <= 0 ||
        (int64_t)frame->width * frame->height > R2M_MAX_PIXELS) return AVERROR_INVALIDDATA;
    if (frame->width != video->width || frame->height != video->height) {
        av_freep(&video->pixels[0]);
        int code = av_image_alloc(video->pixels, video->lines, frame->width, frame->height, AV_PIX_FMT_RGBA, 32);
        if (code < 0) return code;
        video->width = frame->width;
        video->height = frame->height;
    }
    video->scale = sws_getCachedContext(video->scale, frame->width, frame->height, frame->format,
        frame->width, frame->height, AV_PIX_FMT_RGBA, SWS_BILINEAR, NULL, NULL, NULL);
    if (!video->scale) return AVERROR(ENOMEM);
    int rows = sws_scale(video->scale, (const uint8_t *const *)frame->data, frame->linesize,
        0, frame->height, video->pixels, video->lines);
    return rows == frame->height ? 0 : AVERROR_INVALIDDATA;
}

int r2m_video_frame(R2mVideo *video, double position_ms, const uint8_t **rgba,
                    int *width, int *height, int *stride, double *pts_ms) {
    if (video->has_position && (position_ms < video->position || position_ms - video->position > 750.0)) {
        double pts = video->first_pts + position_ms / video->ms_per_tick;
        if (pts <= (double)INT64_MIN || pts >= (double)INT64_MAX) return AVERROR(EINVAL);
        int code = av_seek_frame(video->format, video->stream, (int64_t)pts, AVSEEK_FLAG_BACKWARD);
        if (code < 0) return code;
        avcodec_flush_buffers(video->codec);
        av_frame_unref(video->next);
        av_frame_unref(video->current);
        video->have_next = 0;
        video->drained = 0;
    }
    video->has_position = 1;
    video->position = position_ms;
    int changed = 0;
    for (;;) {
        if (!video->have_next) {
            int code = read_frame(video);
            if (code < 0) return code;
            if (!code) break;
            video->have_next = 1;
        }
        int64_t pts = video->next->best_effort_timestamp;
        if (pts == AV_NOPTS_VALUE) return AVERROR_INVALIDDATA;
        double time = ((double)pts - video->first_pts) * video->ms_per_tick;
        if (time > position_ms) break;
        av_frame_unref(video->current);
        av_frame_move_ref(video->current, video->next);
        video->current_pts = time;
        video->have_next = 0;
        changed = 1;
    }
    if (!changed) return 0;
    int code = convert_frame(video);
    if (code < 0) return code;
    *rgba = video->pixels[0];
    *width = video->width;
    *height = video->height;
    *stride = video->lines[0];
    *pts_ms = video->current_pts;
    return 1;
}

int r2m_video_error(int code, char *message, size_t size) {
    return av_strerror(code, message, size);
}
