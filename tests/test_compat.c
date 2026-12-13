#include "../pc/compat.h"
#include "../pc/pools.h"
#include "../pc/vehicle.h"
#include <assert.h>

static void check_aligned(NativeContext* ctx)
{
	uint8_t* out = (uint8_t*)ctx->args[1];
	assert(((uintptr_t)(out + 24) & 15) == 0);
	out[8] = 9;
	out[109] = 21;
	*ctx->result = ctx->args[2];
}

static void test_wanted(void)
{
	_Alignas(16) uint8_t buf[144] = {0};
	uintptr_t args[3] = {0, (uintptr_t)buf, 0};
	uint64_t result = 0;
	NativeContext ctx = {args, &result, 3};
	wanted_query(&ctx, check_aligned);
	assert(!result && !buf[8] && !buf[109] && args[1]==(uintptr_t)buf);
	for (int offset=0; offset<=8; offset+=8) {
		memset(buf, 0x55, sizeof(buf));
		args[1] = (uintptr_t)(buf + offset);
		args[2] = 1;
		wanted_query(&ctx, check_aligned);
		assert(result && args[1]==(uintptr_t)(buf + offset));
		for (int i=0; i<144; i++)
			assert(buf[i] == (i-offset==8 ? 9 : i-offset==109 ? 21 : 0x55));
	}
}

static void test_files(void)
{
	uint8_t dst[32], src[] = {7,8,9,10};
	uint8_t* files[] = {NULL, NULL, src, NULL};
	size_t sizes[] = {0,0,sizeof(src),0};
	uintptr_t base = (uintptr_t)dst;
	RangeRequest req = {.magic=0x314e4148, .op=3, .source=0x20000001, .dest=base+3, .length=3};
	memset(dst, 0x55, sizeof(dst));
	assert(!read_range(&req, files, sizes, base, base+32));
	assert(req.actual == 3 && dst[2] == 0x55 && dst[3] == 8 && dst[5] == 10 && dst[6] == 0x55);
	req.length=10;
	assert(!read_range(&req, files, sizes, base, base+32) && req.actual == 3);
	req.dest=UINTPTR_MAX-1;
	assert(read_range(&req, files, sizes, base, base+32) == -22 && !req.actual);
	req.dest=base;
	req.source=0x20000005;
	assert(read_range(&req, files, sizes, base, base+32) == -22);
	req.source=0xf0000000;
	assert(read_range(&req, files, sizes, base, base+32) == -22);
}

static void test_clip_names(void)
{
	uint8_t lan[81] = "LAN1";
	lan[16]=1; lan[20]=64; lan[24]=72; lan[28]=sizeof(lan);
	lan[64]=27;
	memcpy(lan+72, "testclip", 9);
	uint8_t buf[2304] = {8};
	buf[252]=27;
	uint8_t* files[4]={lan};
	size_t sizes[4]={sizeof(lan)};
	uintptr_t base=(uintptr_t)buf;
	RangeRequest req={.magic=0x314e4148, .op=4, .length=sizeof(buf), .dest=base};
	assert(!read_range(&req, files, sizes, base, base+sizeof(buf)));
	assert(req.actual==2304 && buf[0]==8 && buf[256]==0 && !strcmp((char*)buf+2272,"testclip"));
	lan[68]=9;
	assert(read_range(&req, files, sizes, base, base+sizeof(buf))==-22 && !req.actual);
	lan[68]=0;
	lan[80]='x';
	assert(read_range(&req, files, sizes, base, base+sizeof(buf))==-22);
	req.length=2303;
	assert(read_range(&req, files, sizes, base, base+sizeof(buf))==-22);
}

int main(void)
{
	MenuPool menu;
	uint32_t flags[2]={1,2};
	TitlePool pool={.base=42,.stride=256,.capacity=2,.count=1,.free_list=128,.info=flags,.required=17};
	assert(pool_view(&menu,&pool)==&menu);
	flags[0]=23;
	assert(menu.base==42 && menu.stride==256 && menu.capacity==2 && menu.count==1 && menu.info[0]==23 && menu.required==17);
	pool.count=3;
	assert(!pool_view(&menu,&pool) && !pool_view(&menu,NULL));
	VehicleRequest request;
	uint8_t original[0xb0];
	for (unsigned i=0; i<sizeof(original); ++i) original[i]=(uint8_t)(i+1);
	convert_vehicle_request(&request, original);
	for (unsigned i=0; i<sizeof(request.bytes); ++i) {
		uint8_t expected = i<0x58 ? original[i] : i>=0x64 && i<0x70 ? original[i-8] :
		                   i>=0xa0 ? original[i-16] : 0;
		assert(request.bytes[i]==expected);
	}
	test_wanted();
	test_files();
	test_clip_names();
	return 0;
}
