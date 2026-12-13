#ifndef LEONIDA_COMPAT_H
#define LEONIDA_COMPAT_H

#include <stdint.h>
#include <stddef.h>
#include <string.h>

/* HAN1 requests use byte ranges. HDT1 has a separate page/slot protocol. */
typedef struct {
	uint32_t magic, op, seq, ack;
	uint64_t dest;
	uint32_t length, actual;
	int32_t status;
	uint32_t source;
} RangeRequest;

_Static_assert(sizeof(RangeRequest) == 0x28 && offsetof(RangeRequest, source) == 0x24, "HAN1 ABI");

static inline uint32_t lan_word(const uint8_t* p)
{
	uint32_t n;
	memcpy(&n, p, sizeof(n));
	return n;
}

/* The menu submits 64 hashes followed by 64 output strings. A missing
 * dictionary name is left empty so the original UI displays the clip ID. */
static inline int clip_names(uint8_t* buf, const uint8_t* lan, size_t size)
{
	if (!lan || size < 64 || memcmp(lan, "LAN1", 4) || lan_word(lan+28) != size) return -22;
	size_t count = lan_word(lan+16), index = lan_word(lan+20), names = lan_word(lan+24);
	if (index < 64 || names > size || index > names || count > (names-index)/8) return -22;
	memset(buf+256, 0, 2048);
	for (unsigned i=0; i<64; i++) {
		uint32_t hash = lan_word(buf+i*4);
		if (!hash) continue;
		size_t lo=0, hi=count;
		while (lo < hi) {
			size_t mid = lo + (hi-lo)/2;
			const uint8_t* item = lan + index + mid*8;
			uint32_t key = lan_word(item);
			if (key < hash) lo = mid + 1;
			else if (key > hash) hi = mid;
			else {
				size_t off = lan_word(item+4);
				if (off >= size-names) return -22;
				const uint8_t* str = lan + names + off;
				const uint8_t* end = memchr(str, 0, size-names-off);
				if (!end) return -22;
				size_t len = (size_t)(end-str);
				memcpy(buf+256+i*32, str, len < 31 ? len : 31);
				break;
			}
		}
	}
	return 0;
}

static inline int read_range(RangeRequest* r, uint8_t* const files[4], const size_t sizes[4],
                             uintptr_t begin, uintptr_t end)
{
	unsigned file = r->source >> 28;
	size_t pos = r->source & 0x0fffffff;
	r->actual = 0;
	if (r->magic != 0x314e4148 || (r->op != 3 && r->op != 4) || file >= 4 || !files[file] ||
	    pos > sizes[file] || r->dest < begin || r->dest > end || r->length > end - r->dest)
		return -22;
	if (r->op == 4) {
		if (r->source != 0 || r->length != 2304) return -22;
		int status = clip_names((uint8_t*)(uintptr_t)r->dest, files[0], sizes[0]);
		if (!status) r->actual = r->length;
		return status;
	}
	size_t left = sizes[file] - pos;
	r->actual = r->length < left ? r->length : (uint32_t)left;
	memcpy((void*)(uintptr_t)r->dest, files[file] + pos, r->actual);
	return 0;
}

/* 0x0D1C6CB33404B6AE writes the fields at offsets 8..109. Win64 writes
 * aligned vectors at +24/+40/+56. The two menu callers use 128-byte buffers. */
typedef struct { uintptr_t* args; uint64_t* result; int32_t count; } NativeContext;
typedef void (*NativeHandler)(NativeContext*);

static inline void wanted_query(NativeContext* ctx, NativeHandler handler)
{
	if (ctx->count != 3 || !ctx->args[1]) {
		handler(ctx);
		return;
	}
	_Alignas(16) uint8_t storage[144];
	uint8_t* aligned = storage + 8;
	uint8_t* out = (uint8_t*)ctx->args[1];
	memcpy(aligned, out, 110);
	ctx->args[1] = (uintptr_t)aligned;
	handler(ctx);
	ctx->args[1] = (uintptr_t)out;
	if (*ctx->result) memcpy(out + 8, aligned + 8, 102);
}
#endif
