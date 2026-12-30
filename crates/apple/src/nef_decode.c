#include <stddef.h>
#include <stdint.h>
#include <string.h>

typedef struct {
    uint32_t meta;
    uint32_t mask;
    int32_t add_bias;
    int32_t neg_bias;
} nk_direct_entry;

static inline uint64_t load_be64_fast(const uint8_t *src, size_t pos) {
    uint64_t v;
    memcpy(&v, src + pos, sizeof(v));
    return __builtin_bswap64(v);
}

static uint64_t __attribute__((noinline)) load_be64_tail(const uint8_t *src, size_t src_len, size_t pos) {
    uint8_t arr[8] = {0};
    if (pos < src_len) {
        size_t avail = src_len - pos;
        if (avail > 8) avail = 8;
        memcpy(arr, src + pos, avail);
    }
    uint64_t v;
    memcpy(&v, arr, sizeof(v));
    return __builtin_bswap64(v);
}

static inline uint64_t load_be64_checked(const uint8_t *src, size_t src_len, size_t pos) {
    if (__builtin_expect(pos <= src_len && src_len - pos >= 8, 1)) {
        return load_be64_fast(src, pos);
    }
    return load_be64_tail(src, src_len, pos);
}

static inline int32_t decode_direct(uint64_t w,
                                    const nk_direct_entry *direct,
                                    size_t direct_mask,
                                    uint32_t prefix_shift,
                                    uint32_t *out_total) {
    nk_direct_entry e = direct[(size_t)(w >> prefix_shift) & direct_mask];
    // The safe Rust entry point accepts arbitrary table bytes. Bound shifts
    // even for non-canonical entries and use wrapping predictor arithmetic.
    uint32_t cb = e.meta & 63u;
    *out_total = (e.meta >> 8) & 63u;
    uint32_t rshift = (e.meta >> 16) & 63u;
    uint32_t sh = (e.meta >> 24) & 31u;
    uint64_t shifted = w << cb;
    uint32_t raw = (uint32_t)(shifted >> rshift) & e.mask;
    uint32_t val = (raw << sh) + (uint32_t)e.add_bias;
    int32_t is_neg = (int32_t)(~((int64_t)shifted >> 63));
    return (int32_t)(val + (uint32_t)(e.neg_bias & is_neg));
}

static inline void unpack_pair_prefix(uint64_t w, uint32_t entry, int32_t *d0, int32_t *d1) {
    *d0 = (int32_t)entry >> 17;
    uint32_t off1 = (entry >> 10) & 0xfu;
    uint32_t dl1 = (entry >> 6) & 0xfu;
    uint64_t shifted1 = w << off1;
    int32_t raw1 = (int32_t)((shifted1 >> 1) >> (63u - dl1));
    int32_t is_neg1 = (int32_t)(~((int64_t)shifted1 >> 63));
    *d1 = raw1 + ((1 - (1 << dl1)) & is_neg1);
}

static inline void decode_pair_direct(const uint8_t *src,
                                      size_t src_len,
                                      size_t *p,
                                      uint32_t *c,
                                      uint64_t *b,
                                      const nk_direct_entry *direct,
                                      size_t direct_mask,
                                      uint32_t prefix_shift,
                                      int32_t *d0,
                                      int32_t *d1) {
    *p += (size_t)(*c >> 3);
    *c &= 7u;
    *b = load_be64_checked(src, src_len, *p) << *c;
    uint32_t t0 = 0;
    *d0 = decode_direct(*b, direct, direct_mask, prefix_shift, &t0);
    *b <<= t0;
    *c += t0;
    if (*c >= 36u) {
        *p += (size_t)(*c >> 3);
        *c &= 7u;
        *b = load_be64_checked(src, src_len, *p) << *c;
    }
    uint32_t t1 = 0;
    *d1 = decode_direct(*b, direct, direct_mask, prefix_shift, &t1);
    *b <<= t1;
    *c += t1;
}

static inline void decode_one_pair(const uint8_t *src,
                                   size_t src_len,
                                   size_t *p,
                                   uint32_t *c,
                                   uint64_t *b,
                                   const uint32_t *pair_table,
                                   const nk_direct_entry *direct,
                                   size_t direct_mask,
                                   uint32_t prefix_shift,
                                   int32_t *d0,
                                   int32_t *d1) {
    *p += (size_t)(*c >> 3);
    *c &= 7u;
    uint64_t w = load_be64_checked(src, src_len, *p) << *c;
    *b = w;
    uint32_t entry = pair_table[w >> 50];
    uint32_t total = entry & 0x3fu;
    if (__builtin_expect(total != 0u, 1)) {
        *b = w << total;
        *c += total;
        unpack_pair_prefix(w, entry, d0, d1);
    } else {
        decode_pair_direct(src, src_len, p, c, b, direct, direct_mask, prefix_shift, d0, d1);
    }
}

static inline uint16_t map_identity(int32_t val, int32_t max_i32, uint32_t *rand_io) {
    int32_t v = val < 0 ? 0 : (val > max_i32 ? max_i32 : val);
    uint32_t r = *rand_io;
    *rand_io = 15700u * (r & 65535u) + (r >> 16);
    uint32_t dec = (uint32_t)(((r & 0x600u) != 0x600u) & (v != 0) & (v != max_i32));
    return (uint16_t)((uint32_t)v - dec);
}

static inline uint16_t map_dither(int32_t val,
                                  int32_t max_i32,
                                  const uint16_t *entries_pairs,
                                  uint32_t *rand_io) {
    int32_t idx = val < 0 ? 0 : (val > max_i32 ? max_i32 : val);
    uint32_t base = entries_pairs[(size_t)idx * 2u];
    uint32_t delta = entries_pairs[(size_t)idx * 2u + 1u];
    uint32_t r = *rand_io;
    uint32_t pixel = base + ((delta * (r & 2047u) + 1024u) >> 12);
    *rand_io = 15700u * (r & 65535u) + (r >> 16);
    return (uint16_t)pixel;
}

void nk_decode_nef_row_pair_prefix(const uint8_t *restrict src,
                                   size_t src_len,
                                   size_t *restrict pos_io,
                                   uint32_t *restrict consumed_io,
                                   uint64_t *restrict bits_io,
                                   const uint32_t *restrict pair_table,
                                   const nk_direct_entry *restrict direct,
                                   size_t direct_mask,
                                   uint32_t prefix_shift,
                                   int32_t *restrict pred_up1,
                                   int32_t *restrict pred_up2,
                                   uint32_t *restrict rand_io,
                                   int32_t max_i32,
                                   const uint16_t *restrict dither_pairs,
                                   uint16_t *restrict dst,
                                   size_t width) {
    size_t p = *pos_io;
    uint32_t c = *consumed_io;
    uint64_t b = *bits_io;
    uint32_t rand = *rand_io;
    const size_t safe_end = src_len >= 16u ? (src_len - 16u) : 0u;

    int32_t d0 = 0, d1 = 0;
    decode_one_pair(src, src_len, &p, &c, &b, pair_table, direct, direct_mask, prefix_shift, &d0, &d1);
    int32_t pred_left1 = (int32_t)((uint32_t)(*pred_up1) + (uint32_t)d0);
    int32_t pred_left2 = (int32_t)((uint32_t)(*pred_up2) + (uint32_t)d1);
    *pred_up1 = pred_left1;
    *pred_up2 = pred_left2;

    if (!dither_pairs) {
        dst[0] = map_identity(pred_left1, max_i32, &rand);
        dst[1] = map_identity(pred_left2, max_i32, &rand);

        size_t col = 2u;
        size_t limit4 = width - ((width - 2u) & 3u);
        for (; col < limit4; col += 4u) {
            p += (size_t)(c >> 3);
            c &= 7u;
            uint64_t wa = (__builtin_expect(p < safe_end, 1)
                               ? load_be64_fast(src, p)
                               : load_be64_tail(src, src_len, p))
                          << c;
            uint32_t ea = pair_table[wa >> 50];
            uint32_t ta = ea & 0x3fu;
            int32_t a0, a1, b0, b1;
            if (__builtin_expect(ta != 0u, 1)) {
                uint64_t wb = wa << ta;
                uint32_t eb = pair_table[wb >> 50];
                uint32_t tb = eb & 0x3fu;
                if (__builtin_expect(tb != 0u, 1)) {
                    b = wb << tb;
                    c += ta + tb;
                    unpack_pair_prefix(wa, ea, &a0, &a1);
                    unpack_pair_prefix(wb, eb, &b0, &b1);
                } else {
                    b = wb;
                    c += ta;
                    unpack_pair_prefix(wa, ea, &a0, &a1);
                    decode_pair_direct(src, src_len, &p, &c, &b, direct, direct_mask, prefix_shift, &b0, &b1);
                }
            } else {
                b = wa;
                decode_pair_direct(src, src_len, &p, &c, &b, direct, direct_mask, prefix_shift, &a0, &a1);
                decode_one_pair(src, src_len, &p, &c, &b, pair_table, direct, direct_mask, prefix_shift, &b0, &b1);
            }
            pred_left1 = (int32_t)((uint32_t)pred_left1 + (uint32_t)a0);
            pred_left2 = (int32_t)((uint32_t)pred_left2 + (uint32_t)a1);
            dst[col] = map_identity(pred_left1, max_i32, &rand);
            dst[col + 1u] = map_identity(pred_left2, max_i32, &rand);
            pred_left1 = (int32_t)((uint32_t)pred_left1 + (uint32_t)b0);
            pred_left2 = (int32_t)((uint32_t)pred_left2 + (uint32_t)b1);
            dst[col + 2u] = map_identity(pred_left1, max_i32, &rand);
            dst[col + 3u] = map_identity(pred_left2, max_i32, &rand);
        }
        if (col < width) {
            decode_one_pair(src, src_len, &p, &c, &b, pair_table, direct, direct_mask, prefix_shift, &d0, &d1);
            pred_left1 = (int32_t)((uint32_t)pred_left1 + (uint32_t)d0);
            pred_left2 = (int32_t)((uint32_t)pred_left2 + (uint32_t)d1);
            dst[col] = map_identity(pred_left1, max_i32, &rand);
            dst[col + 1u] = map_identity(pred_left2, max_i32, &rand);
        }
    } else {
        dst[0] = map_dither(pred_left1, max_i32, dither_pairs, &rand);
        dst[1] = map_dither(pred_left2, max_i32, dither_pairs, &rand);

        size_t col = 2u;
        size_t limit4 = width - ((width - 2u) & 3u);
        for (; col < limit4; col += 4u) {
            p += (size_t)(c >> 3);
            c &= 7u;
            uint64_t wa = (__builtin_expect(p < safe_end, 1)
                               ? load_be64_fast(src, p)
                               : load_be64_tail(src, src_len, p))
                          << c;
            uint32_t ea = pair_table[wa >> 50];
            uint32_t ta = ea & 0x3fu;
            int32_t a0, a1, b0, b1;
            if (__builtin_expect(ta != 0u, 1)) {
                uint64_t wb = wa << ta;
                uint32_t eb = pair_table[wb >> 50];
                uint32_t tb = eb & 0x3fu;
                if (__builtin_expect(tb != 0u, 1)) {
                    b = wb << tb;
                    c += ta + tb;
                    unpack_pair_prefix(wa, ea, &a0, &a1);
                    unpack_pair_prefix(wb, eb, &b0, &b1);
                } else {
                    b = wb;
                    c += ta;
                    unpack_pair_prefix(wa, ea, &a0, &a1);
                    decode_pair_direct(src, src_len, &p, &c, &b, direct, direct_mask, prefix_shift, &b0, &b1);
                }
            } else {
                b = wa;
                decode_pair_direct(src, src_len, &p, &c, &b, direct, direct_mask, prefix_shift, &a0, &a1);
                decode_one_pair(src, src_len, &p, &c, &b, pair_table, direct, direct_mask, prefix_shift, &b0, &b1);
            }
            pred_left1 = (int32_t)((uint32_t)pred_left1 + (uint32_t)a0);
            pred_left2 = (int32_t)((uint32_t)pred_left2 + (uint32_t)a1);
            dst[col] = map_dither(pred_left1, max_i32, dither_pairs, &rand);
            dst[col + 1u] = map_dither(pred_left2, max_i32, dither_pairs, &rand);
            pred_left1 = (int32_t)((uint32_t)pred_left1 + (uint32_t)b0);
            pred_left2 = (int32_t)((uint32_t)pred_left2 + (uint32_t)b1);
            dst[col + 2u] = map_dither(pred_left1, max_i32, dither_pairs, &rand);
            dst[col + 3u] = map_dither(pred_left2, max_i32, dither_pairs, &rand);
        }
        if (col < width) {
            decode_one_pair(src, src_len, &p, &c, &b, pair_table, direct, direct_mask, prefix_shift, &d0, &d1);
            pred_left1 = (int32_t)((uint32_t)pred_left1 + (uint32_t)d0);
            pred_left2 = (int32_t)((uint32_t)pred_left2 + (uint32_t)d1);
            dst[col] = map_dither(pred_left1, max_i32, dither_pairs, &rand);
            dst[col + 1u] = map_dither(pred_left2, max_i32, dither_pairs, &rand);
        }
    }

    *pos_io = p;
    *consumed_io = c;
    *bits_io = b;
    *rand_io = rand;
}
