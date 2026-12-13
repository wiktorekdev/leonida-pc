#ifndef LEONIDA_VEHICLE_H
#define LEONIDA_VEHICLE_H

#include <stdint.h>
#include <string.h>

/* PS5 0x71DD370 vs Xbox 0x4ABE250. The common request builder consumes
 * through +0x57. The list count/pointer shift by 8, the final vector
 * and its trailing overrides by 16. The menu clears the two gaps. */
typedef struct { _Alignas(16) uint8_t bytes[0xc0]; } VehicleRequest;
static inline void convert_vehicle_request(VehicleRequest* out, const uint8_t* src)
{
	memset(out, 0, sizeof(*out));
	memcpy(out->bytes, src, 0x58);
	memcpy(out->bytes + 0x64, src + 0x5c, 12);
	memcpy(out->bytes + 0xa0, src + 0x90, 0x20);
}
#endif
