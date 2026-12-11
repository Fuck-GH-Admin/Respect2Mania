/* Minimal FFmpeg capability/size probe; not the production Rust media backend. */
#include <errno.h>
#include <inttypes.h>
#include <stdio.h>
#include <stdlib.h>
#include <libavcodec/avcodec.h>
#include <libavformat/avformat.h>
#include <libavutil/error.h>
#include <libavutil/imgutils.h>
#include <libavutil/mem.h>
#include <libswscale/swscale.h>

static void check(int code, const char *context) {
    if (code < 0) {
        char error[AV_ERROR_MAX_STRING_SIZE];
        av_strerror(code, error, sizeof error);
        fprintf(stderr, "%s: %s\n", context, error);
        exit(1);
    }
}
static void require(int ok, const char *message) {
    if (!ok) { fprintf(stderr, "%s\n", message); exit(1); }
}

static void convert_frame(AVFrame *frame) {
    require(frame->width == 64 && frame->height == 48, "Unexpected synthetic fixture size");
    struct SwsContext *scale = sws_getContext(
        frame->width, frame->height, (enum AVPixelFormat)frame->format,
        frame->width, frame->height, AV_PIX_FMT_RGBA, SWS_BILINEAR, NULL, NULL, NULL);
    require(scale != NULL, "Cannot initialize RGBA conversion");
    uint8_t *pixels[4] = {0};
    int strides[4] = {0};
    check(av_image_alloc(pixels, strides, frame->width, frame->height, AV_PIX_FMT_RGBA, 32), "RGBA allocation");
    int rows = sws_scale(scale, (const uint8_t *const *)frame->data, frame->linesize,
                         0, frame->height, pixels, strides);
    require(rows == frame->height, "RGBA conversion incomplete");
    require(pixels[0][3] == 255, "Invalid RGBA alpha");
    av_freep(&pixels[0]);
    sws_freeContext(scale);
}

static int decode_one(AVFormatContext *format, AVCodecContext *codec, int stream, AVFrame *frame) {
    AVPacket *packet = av_packet_alloc();
    require(packet != NULL, "Cannot allocate packet");
    int drained = 0;
    for (;;) {
        int status = avcodec_receive_frame(codec, frame);
        if (status >= 0) { av_packet_free(&packet); return 1; }
        if (status == AVERROR_EOF) { av_packet_free(&packet); return 0; }
        if (status != AVERROR(EAGAIN)) check(status, "Receive frame");
        if (drained) { av_packet_free(&packet); return 0; }
        for (;;) {
            status = av_read_frame(format, packet);
            if (status < 0 || packet->stream_index == stream) break;
            av_packet_unref(packet);
        }
        if (status == AVERROR_EOF) {
            check(avcodec_send_packet(codec, NULL), "Flush decoder");
            drained = 1;
        } else {
            check(status, "Read packet");
            check(avcodec_send_packet(codec, packet), "Send packet");
            av_packet_unref(packet);
        }
    }
}

static void probe(const char *file, enum AVCodecID expected) {
    AVFormatContext *format = NULL;
    check(avformat_open_input(&format, file, NULL, NULL), "Open container");
    check(avformat_find_stream_info(format, NULL), "Read stream info");
    const AVCodec *decoder = NULL;
    int stream = av_find_best_stream(format, AVMEDIA_TYPE_VIDEO, -1, -1, &decoder, 0);
    check(stream, "Find video stream");
    require(decoder && decoder->id == expected, "Wrong decoder selected");
    AVCodecContext *codec = avcodec_alloc_context3(decoder);
    require(codec != NULL, "Cannot allocate decoder");
    check(avcodec_parameters_to_context(codec, format->streams[stream]->codecpar), "Copy parameters");
    check(avcodec_open2(codec, decoder, NULL), "Open decoder");
    AVFrame *frame = av_frame_alloc();
    require(frame != NULL, "Cannot allocate frame");
    require(decode_one(format, codec, stream, frame), "No decoded frame");
    convert_frame(frame);
    int64_t first = frame->best_effort_timestamp;
    av_frame_unref(frame);
    int64_t start = format->streams[stream]->start_time;
    if (start == AV_NOPTS_VALUE) start = 0;
    check(av_seek_frame(format, stream, start, AVSEEK_FLAG_BACKWARD), "Seek to start");
    avcodec_flush_buffers(codec);
    require(decode_one(format, codec, stream, frame), "No frame after seek");
    convert_frame(frame);
    printf("PASS %s decoder=%s first_pts=%" PRId64 " seek_pts=%" PRId64 " rgba=64x48\n",
           file, decoder->name, first, frame->best_effort_timestamp);
    av_frame_free(&frame);
    avcodec_free_context(&codec);
    avformat_close_input(&format);
}

int main(int argc, char **argv) {
    if (argc != 3) { fprintf(stderr, "Usage: probe sample.mp4 sample.webm\n"); return 2; }
    printf("FFmpeg: %s\nConfiguration: %s\n", av_version_info(), avcodec_configuration());
    void *iterator = NULL;
    const AVCodec *codec;
    int decoders = 0;
    while ((codec = av_codec_iterate(&iterator))) {
        require(!av_codec_is_encoder(codec), "Unexpected encoder in minimal build");
        if (av_codec_is_decoder(codec)) {
            printf("decoder: %s\n", codec->name);
            require(codec->id == AV_CODEC_ID_H264 || codec->id == AV_CODEC_ID_VP8,
                    "Unexpected decoder in minimal build");
            decoders++;
        }
    }
    require(decoders >= 2, "Required decoders missing");
    void *demux_iter = NULL;
    const AVInputFormat *demuxer;
    while ((demuxer = av_demuxer_iterate(&demux_iter))) printf("demuxer: %s\n", demuxer->name);
    probe(argv[1], AV_CODEC_ID_H264);
    probe(argv[2], AV_CODEC_ID_VP8);
    return 0;
}
