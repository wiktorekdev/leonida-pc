#ifndef LEONIDA_POOLS_H
#define LEONIDA_POOLS_H

#include <stdint.h>
#include <stddef.h>

/* Both engines store pool entries in place. Xbox added a free list before
 * the pointer to the per-entry flags. Present a PS5 header, keeping both
 * storage and generation flags live and owned by the game. */
typedef struct {
	uintptr_t base;
	uint32_t stride, capacity, count;
	uint32_t reserved[3];
	const uint32_t* info;
	uint32_t required;
} MenuPool;

typedef struct {
	uintptr_t base;
	uint32_t stride, capacity, count;
	uint32_t reserved[3];
	uint64_t free_list;
	const uint32_t* info;
	uint32_t required;
} TitlePool;

_Static_assert(offsetof(TitlePool, info) == 0x28 && sizeof(TitlePool) == 0x38, "Xbox pool ABI");
_Static_assert(offsetof(MenuPool, info) == 0x20 && offsetof(MenuPool, required) == 0x28, "Leonida pool ABI");

static inline const MenuPool* pool_view(MenuPool* view, const TitlePool* src)
{
	if (!src || !src->base || !src->info || !src->stride || !src->capacity ||
	    src->capacity > 0x20000 || src->count > src->capacity)
		return NULL;
	*view = (MenuPool){.base = src->base, .stride = src->stride, .capacity = src->capacity,
	                   .count = src->count, .info = src->info, .required = src->required};
	return view;
}
#endif
