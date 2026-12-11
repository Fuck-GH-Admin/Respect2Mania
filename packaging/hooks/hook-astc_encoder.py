# The upstream loader falls back to its portable decoder when a SIMD variant
# is unavailable. Keep that decoder for every supported texture format.
excludedimports = [
    "astc_encoder._encoder_avx2",
    "astc_encoder._encoder_sse41",
    "astc_encoder._encoder_sse2",
    "astc_encoder._encoder_neon",
]
