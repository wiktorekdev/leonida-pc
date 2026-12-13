/* LeonidaPC v0.6: runs the original PS5 Leonida menu (menu.so from LeonidaLoader_v0.6.elf) inside LarpCity's
 * Xbox GTA VI process. Install sequence after Kyty's src/loader/modMenu.cpp (the PS5 loader's behaviour);
 * the Xbox side (addresses, ABI) comes from tools/gen_v06.py, which writes leonida-v06/patch.bin.
 *
 * The menu is SysV code mapped at its fixed address 0x9200400000. Everything it calls in the game goes through
 * SysV->Win64 thunks in the "low" block; everything that calls the menu here uses sysv_abi function pointers. */
#include <windows.h>
#include <tlhelp32.h>
#include <io.h>
#include <fcntl.h>
#include <direct.h>
#include <stdarg.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include "pools.h"
#include "vehicle.h"
#include "compat.h"

#define SYSV __attribute__((sysv_abi))

#define MENU_BASE 0x9200400000ull
#define CAVE_BASE 0x9200600000ull
#define CTRL_BASE 0x9200000000ull
#define CTRL_SIZE 0x100000
#define LOW_SIZE 0x40000 /* thunks and stubs; must sit below 4 GiB */
#define ZERO_SIZE 0x1000000
#define LOW_ONE 0x0
#define LOW_FAKESLOT 0x100
#define LOW_POOLS 0x120
#define LOW_MISSBITS 0x200
#define LOW_WORLDS 0xa00
#define LOW_TRACE 0x30000

/* Xbox title RVAs (NOTES.md) */
#define X_IMAGE_SLOT 0x6568698u
#define X_IMAGE_ORIG 0x4036E60u
#define X_SPECIAL_IMAGE 0x4037AA0u
#define X_RENDER_SIZE 0x99FECF8u
#define X_ONACQUIRE_SLOT 0x6568938u
#define X_ONACQUIRE_ORIG 0x4E735D0u
#define X_PPID_LOCK_CALL 0x450449Au
#define X_NATIVE_LOCK 0x4B40u
#define X_HUD_OBJECT 0x78AEF28u
#define X_HUD_LIST 0x999ABA0u

typedef struct {
	uint64_t entry, guard, flag, tramp, open, chain[3], ours[3], impA, impB, impTable, acq_orig, reserved;
} Layout;

static uintptr_t g_game, g_low, g_zero, g_menu_end;
static Layout L;
static uint8_t* g_block;
static uint8_t* g_zeros;
static uint8_t* g_files[4];
static size_t g_file_size[4];
static char g_dir[MAX_PATH]; /* ...\mods\ */
static char g_log_path[MAX_PATH];

static void LOG(const char* fmt, ...)
{
	char line[600];
	va_list ap;
	va_start(ap, fmt);
	int n = vsnprintf(line, sizeof(line) - 2, fmt, ap);
	va_end(ap);
	if (n < 0) return;
	if (n > (int)sizeof(line) - 2) n = sizeof(line) - 2;
	line[n++] = '\n';
	HANDLE f = CreateFileA(g_log_path, FILE_APPEND_DATA, FILE_SHARE_READ | FILE_SHARE_WRITE, NULL, OPEN_ALWAYS, 0, NULL);
	if (f == INVALID_HANDLE_VALUE) return;
	DWORD w;
	WriteFile(f, line, (DWORD)n, &w, NULL);
	CloseHandle(f);
}

static uint8_t* read_file(const char* name, size_t* size)
{
	char p[MAX_PATH];
	snprintf(p, sizeof(p), "%sleonida-v06\\%s", g_dir, name);
	HANDLE f = CreateFileA(p, GENERIC_READ, FILE_SHARE_READ, NULL, OPEN_EXISTING, 0, NULL);
	if (f == INVALID_HANDLE_VALUE) return NULL;
	DWORD n = GetFileSize(f, NULL), got = 0;
	uint8_t* b = VirtualAlloc(NULL, n + 1, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
	if (b && (!ReadFile(f, b, n, &got, NULL) || got != n)) b = NULL;
	CloseHandle(f);
	if (size) *size = n;
	return b;
}

/* ---- PS5 imports (SysV) ------------------------------------------------------------------------------------ */

#define SCE_ERR(e) ((int)(0x80020000u | (e)))

static void data_path(const char* ps5, char* out, size_t n)
{
	/* /data/leonida/... -> mods\leonida-v06\data\leonida\... */
	snprintf(out, n, "%sleonida-v06%s", g_dir, ps5);
	for (char* p = out + strlen(g_dir); *p; ++p)
		if (*p == '/') *p = '\\';
}

static SYSV int imp_gettimeofday(int64_t* tv)
{
	FILETIME ft;
	GetSystemTimeAsFileTime(&ft);
	uint64_t t = ((uint64_t)ft.dwHighDateTime << 32 | ft.dwLowDateTime) - 116444736000000000ull;
	tv[0] = (int64_t)(t / 10000000);
	tv[1] = (int64_t)(t % 10000000 / 10);
	return 0;
}

static SYSV int imp_utc_to_local(int64_t utc, int64_t* local, int64_t* tz, int64_t* dst)
{
	TIME_ZONE_INFORMATION z;
	DWORD r = GetTimeZoneInformation(&z);
	LONG bias = z.Bias + (r == TIME_ZONE_ID_DAYLIGHT ? z.DaylightBias : r == TIME_ZONE_ID_STANDARD ? z.StandardBias : 0);
	if (local) *local = utc - (int64_t)bias * 60;
	if (tz) tz[0] = -(int64_t)bias * 60;
	if (dst) *dst = 0;
	return 0;
}

static SYSV int imp_open(const char* path, int flags, int mode)
{
	(void)mode;
	char p[MAX_PATH];
	data_path(path, p, sizeof(p));
	int f = _O_BINARY | ((flags & 3) == 0 ? _O_RDONLY : (flags & 3) == 1 ? _O_WRONLY : _O_RDWR);
	if (flags & 0x8) f |= _O_APPEND;
	if (flags & 0x200) f |= _O_CREAT;
	if (flags & 0x400) f |= _O_TRUNC;
	if (flags & 0x800) f |= _O_EXCL;
	int fd = _open(p, f, _S_IREAD | _S_IWRITE);
	return fd < 0 ? SCE_ERR(2) : fd;
}
static SYSV int64_t imp_write(int fd, const void* b, uint64_t n) { int r = _write(fd, b, (unsigned)n); return r < 0 ? SCE_ERR(9) : r; }
static SYSV int64_t imp_read(int fd, void* b, uint64_t n) { int r = _read(fd, b, (unsigned)n); return r < 0 ? SCE_ERR(9) : r; }
static SYSV int imp_close(int fd) { return _close(fd) < 0 ? SCE_ERR(9) : 0; }
static SYSV int64_t imp_lseek(int fd, int64_t off, int whence) { int64_t r = _lseeki64(fd, off, whence); return r < 0 ? SCE_ERR(22) : r; }
static SYSV int imp_mkdir(const char* path, int mode)
{
	(void)mode;
	char p[MAX_PATH];
	data_path(path, p, sizeof(p));
	return _mkdir(p) == 0 ? 0 : SCE_ERR(17); /* EEXIST: the menu creates its folders every start */
}
static SYSV int imp_rename(const char* from, const char* to)
{
	char a[MAX_PATH], b[MAX_PATH];
	data_path(from, a, sizeof(a));
	data_path(to, b, sizeof(b));
	return MoveFileExA(a, b, MOVEFILE_REPLACE_EXISTING) ? 0 : SCE_ERR(2);
}

/* ---- input: XInput + keyboard -> ScePadData ----------------------------------------------------------------- */

typedef struct {
	DWORD packet;
	WORD buttons;
	BYTE lt, rt;
	SHORT lx, ly, rx, ry;
} XState;
static DWORD(WINAPI* g_xinput)(DWORD, XState*);
static int key(int vk) { return (GetAsyncKeyState(vk) & 0x8000) != 0; }
static uint8_t axis(SHORT v, int invert) { int a = (v >> 8) + 128; return (uint8_t)(invert ? 255 - a : a); }

static SYSV int pc_pad_read(int handle, uint8_t* pad)
{
	(void)handle;
	static const struct { WORD x; uint32_t ps; } map[] = {
	    {0x0040, 0x0002}, {0x0080, 0x0004}, {0x0010, 0x0008}, {0x0001, 0x0010}, {0x0008, 0x0020}, {0x0002, 0x0040},
	    {0x0004, 0x0080}, {0x0100, 0x0400}, {0x0200, 0x0800}, {0x8000, 0x1000}, {0x2000, 0x2000}, {0x1000, 0x4000},
	    {0x4000, 0x8000},
	};
	uint32_t b = 0;
	uint8_t lx = 128, ly = 128, rx = 128, ry = 128, l2 = 0, r2 = 0;
	XState s;
	if (g_xinput && g_xinput(0, &s) == 0) {
		for (size_t i = 0; i < sizeof(map) / sizeof(map[0]); ++i)
			if (s.buttons & map[i].x) b |= map[i].ps;
		l2 = s.lt, r2 = s.rt;
		if (l2 > 30) b |= 0x100;
		if (r2 > 30) b |= 0x200;
		lx = axis(s.lx, 0), ly = axis(s.ly, 1), rx = axis(s.rx, 0), ry = axis(s.ry, 1);
	}
	DWORD pid = 0;
	GetWindowThreadProcessId(GetForegroundWindow(), &pid);
	if (pid == GetCurrentProcessId()) {
		if ((key(VK_F4) && !key(VK_MENU)) || key(VK_F8)) b |= 0x0024; /* R3 + right: open/close */
		if (key(VK_UP)) b |= 0x0010;
		if (key(VK_RIGHT)) b |= 0x0020;
		if (key(VK_DOWN)) b |= 0x0040;
		if (key(VK_LEFT)) b |= 0x0080;
		if (key(VK_RETURN)) b |= 0x4000;
		if (key(VK_BACK)) b |= 0x2000;
		if (key(VK_PRIOR)) b |= 0x0400;
		if (key(VK_NEXT)) b |= 0x0800;
		if (key(VK_HOME)) b |= 0x0100;
		if (key(VK_END)) b |= 0x0200;
		if (key(VK_INSERT)) b |= 0x8000;
		if (key(VK_DELETE)) b |= 0x1000;
	}
	memset(pad, 0, 0x60);
	memcpy(pad, &b, 4);
	pad[4] = lx, pad[5] = ly, pad[6] = rx, pad[7] = ry, pad[8] = l2, pad[9] = r2;
	pad[0x4c] = 1; /* connected */
	return 0;
}

/* ---- calls into the menu (SysV) ----------------------------------------------------------------------------- */

typedef SYSV int (*PadHook)(int, void*);
typedef SYSV void (*AcqHook)(intptr_t);
typedef SYSV void (*Entry)(void);
static Entry g_entry_stub;

static volatile LONG g_busy;
static LARGE_INTEGER g_freq, g_last;
static uint64_t g_ticks;

static void refresh_pools(void)
{
	static const uint32_t rva[] = {0xABB6918, 0xABBE8C8};
	static MenuPool views[2];
	const MenuPool** slots = (const MenuPool**)(g_low + LOW_POOLS);
	for (unsigned i = 0; i < 2; ++i) {
		const TitlePool* pool = *(const TitlePool* const*)(g_game + rva[i]);
		const MenuPool* view = pool_view(&views[i], pool);
		if (view && !slots[i])
			LOG("%s pool: %u/%u stride %u", i ? "vehicle" : "ped", view->count, view->capacity, view->stride);
		slots[i] = view;
	}
	static MenuPool worlds[32];
	const TitlePool* const* table = (const TitlePool* const*)(g_game + 0xABBE7C0);
	const MenuPool** mapped = (const MenuPool**)(g_low + LOW_WORLDS);
	for (unsigned i = 0; i < 32; ++i) mapped[i] = pool_view(&worlds[i], table[i]);
}

void pc_script_tick(void)
{
	if (InterlockedCompareExchange(&g_busy, 1, 0)) return;
	LARGE_INTEGER now;
	QueryPerformanceCounter(&now);
	/* ponytail: one menu frame per >= 14 ms of PLAYER_PED_ID calls; use a game frame counter if pacing matters. */
	if ((now.QuadPart - g_last.QuadPart) * 1000 >= g_freq.QuadPart * 14) {
		g_last = now;
		refresh_pools();
		const TitlePool* jobs = *(const TitlePool* const*)(g_game + 0x99AAD38);
		if (jobs && jobs->capacity && jobs->count + 1 >= jobs->capacity && !(g_ticks % 60))
			LOG("pool 2B868553 near capacity: %u/%u", jobs->count, jobs->capacity);
		uint8_t pad[0x80];
		((PadHook)(MENU_BASE + L.ours[0]))(1, pad);
		g_entry_stub();
		if (!(++g_ticks % 600)) {
			unsigned icons = 0;
			for (unsigned i = 0; i < 74; ++i) icons += g_zeros[0x12a0 + i] != 0;
			LOG("icons %u/74, player %p, state 0x%x", icons, *(void**)(g_game + 0xAB56E38),
			    *(uint32_t*)(MENU_BASE + 0x11a360));
			LOG("tick %llu open %u hud %p", (unsigned long long)g_ticks, *(uint32_t*)(MENU_BASE + L.open),
			    *(void**)(g_block + 0x100));
		}
	}
	InterlockedExchange(&g_busy, 0);
}

/* ---- HUD movie (see pc.c): the PS5 loader's find_hud test on what OnAcquire and the HUD list show ---------- */

static int readable(uintptr_t p, size_t n)
{
	MEMORY_BASIC_INFORMATION m;
	if (p < 0x10000 || !VirtualQuery((void*)p, &m, sizeof(m)) || m.State != MEM_COMMIT) return 0;
	if (m.Protect & (PAGE_NOACCESS | PAGE_GUARD)) return 0;
	return p + n <= (uintptr_t)m.BaseAddress + m.RegionSize;
}
static uintptr_t rd(uintptr_t p) { return readable(p, 8) ? *(uintptr_t*)p : 0; }

static uintptr_t g_seen[64], g_cand[16];
static unsigned g_seen_n, g_cand_n;

static uint32_t score_of(uintptr_t obj)
{
	uintptr_t desc = rd(obj + 0xc0), p = desc ? rd(rd(desc + 0x58) + 0xd8) : 0;
	if (p && (p = rd(p)) != 0 && readable(p + 0xe0, 4)) return *(uint32_t*)(p + 0xe0);
	return 0;
}

static void consider(uintptr_t obj)
{
	for (unsigned i = 0; i < g_seen_n; ++i)
		if (g_seen[i] == obj) return;
	uintptr_t desc = rd(obj + 0xc0);
	if (!desc) return;
	if (g_seen_n < 64) g_seen[g_seen_n++] = obj;
	uintptr_t info = rd(desc + 0x48), name = info ? rd(info + 0x68) : 0;
	char s[0x80] = "";
	if (name && readable(name, sizeof(s) - 1)) memcpy(s, (void*)name, sizeof(s) - 1);
	if ((strstr(s, ",824569,") || strstr(s, ",824949,")) && g_cand_n < 16) g_cand[g_cand_n++] = obj;
}

static void pick_hud(void)
{
	uint32_t best = 0;
	uintptr_t hud = 0;
	for (unsigned i = 0; i < g_cand_n; ++i) {
		uint32_t sc = score_of(g_cand[i]);
		if (sc >= best) best = sc, hud = g_cand[i];
	}
	if (hud && best >= 10 && *(uintptr_t*)(g_block + 0x100) != hud) {
		*(uintptr_t*)(g_block + 0x100) = hud;
		LOG("hud = %p score %u", (void*)hud, best);
	}
}

static void pc_acq(intptr_t obj)
{
	if (*(uintptr_t*)(g_block + 0x100) != (uintptr_t)obj) consider((uintptr_t)obj);
	/* Hundreds of movie acquisitions per script frame while streaming.
	 * Until the first live frame the script pad poll can be seconds apart. */
	if (*(uint32_t*)(MENU_BASE + 0x11a360) & 0x0c)
		*(uint32_t*)(MENU_BASE + 0x11a3f4) = 0;
	((AcqHook)(MENU_BASE + L.ours[2]))(obj);
}

/* The normal img:// handler expects a TXD. Leonida also asks for the
 * engine's live HUD blur surface by name, with no dictionary. Use the
 * title's special-image path, with the Xbox manager and rect ABI. */
typedef void* (*ImageLoader)(void* self, void* request, const uintptr_t* url);
typedef void* (*SpecialImage)(void* manager, uint32_t hash, uint32_t flags, const float* rect);

static void* pc_image(void* self, void* request, const uintptr_t* url)
{
	const char* name = (const char*)(*url & ~(uintptr_t)3) + 12;
	if (strcmp(name, "img://0/-583927178") != 0)
		return ((ImageLoader)(g_game + X_IMAGE_ORIG))(self, request, url);

	void* manager = *(void**)((uint8_t*)self + 0x18);
	const int32_t* size = (const int32_t*)(g_game + X_RENDER_SIZE);
	if (!manager || size[0] <= 0 || size[1] <= 0 || size[0] > 8192 || size[1] > 8192) {
		LOG("HUD blur unavailable: %dx%d manager %p", size[0], size[1], manager);
		return NULL;
	}
	_Alignas(16) float rect[4] = {0, 0, (float)size[0], (float)size[1]};
	uint32_t flags = *(uint32_t*)((uint8_t*)request + 0x10);
	void* image = ((SpecialImage)(g_game + X_SPECIAL_IMAGE))(manager, 0xDD31FA76u, flags, rect);
	LOG("HUD blur %dx%d image %p", size[0], size[1], image);
	return image;
}

/* The Xbox label lookup has a third argument selecting the empty-string
 * fallback that the PS5 routine always uses. */
static const char* pc_label(void* context, uint32_t hash)
{
	typedef const char* (*Lookup)(void*, uint32_t, int);
	return ((Lookup)(g_game + 0xB85CF0))(context, hash, 1);
}

typedef int (*CreateVehicle)(VehicleRequest*, const void*, int32_t*);

static int pc_create_vehicle(const uint8_t* src, const void* callbacks, int32_t* status)
{
	VehicleRequest request;
	convert_vehicle_request(&request, src);
	/* All four v0.6 callers pass three empty 32-byte callback descriptors.
	 * A non-empty descriptor would contain SysV functions, not Win64. */
	static const uint8_t empty[0x60] = {0};
	if (memcmp(callbacks, empty, sizeof(empty))) {
		LOG("Unsupported vehicle request callback");
		*status = 4;
		return -1;
	}
	return ((CreateVehicle)(g_game + 0x4ABE250))(&request, callbacks, status);
}

/* ---- data helper: serves anims/data/spawn/lhm to the menu (Kyty HelperThread) ------------------------------- */

/* PS5 returns a 12-byte descriptor in RAX:EDX. The Win64 routines take
 * an explicit output pointer. Match the first model variation used on PS5. */
typedef struct { uint32_t key, group, flags; } ModelDesc;
typedef struct { uint32_t reserved, count; const uint32_t* entries; } ModelVariants;
static void pc_model(ModelDesc* out, uint64_t model, uint32_t key)
{
	typedef const ModelVariants* (*Variants)(uint64_t);
	typedef void (*MakeDesc)(ModelDesc*, uint64_t, uint32_t);
	if (!key) {
		const ModelVariants* variants = ((Variants)(g_game + 0xFB4C70))(model);
		if (variants && variants->count && variants->entries) key = variants->entries[0];
	}
	if (key) ((MakeDesc)(g_game + 0x27946F0))(out, model, key);
	else *out = (ModelDesc){.flags = 0xff030025};
	LOG("model %llx descriptor %x/%x flags %x", (unsigned long long)model, out->key, out->group, out->flags);
}

static uintptr_t pc_request_model(ModelDesc* desc, unsigned mode, void* request)
{
	typedef uintptr_t (*Request)(ModelDesc*, unsigned, void*, void*, void*);
	_Alignas(32) uint8_t callbacks[64] = {0};
	uintptr_t ticket = ((Request)(g_game + 0x7A0F00))(desc, mode, request, callbacks, callbacks + 32);
	LOG("model request %x mode %u ticket %p", desc->key, mode, (void*)ticket);
	return ticket;
}

/* Object request fields match through the variant at +176. The menu
 * supplies four empty 32-byte callback descriptors on the SysV stack.
 * The Win64 submitter takes pointers to four separate descriptors. */
static int pc_object(void* queue, const void* request, uint16_t flags, const void* owner, void* result)
{
	typedef int (*Submit)(void*, const void*, uint16_t, const void*, void*, void*, void*, void*, void*);
	_Alignas(32) uint8_t callbacks[4][32] = {0};
	int id = ((Submit)(g_game + 0x12772B0))(queue, request, flags, owner, result,
	                                      callbacks[0], callbacks[1], callbacks[2], callbacks[3]);
	LOG("object request id %d", id);
	return id;
}

static void pc_wanted(NativeContext* ctx)
{
	wanted_query(ctx, (NativeHandler)(g_game + 0x3E881F0));
}

static void serve_range(volatile RangeRequest* box)
{
	uint32_t seq = box->seq;
	if ((seq & 1) || seq == box->ack) return;
	MemoryBarrier();
	RangeRequest req = *box;
	if (req.seq != seq || box->seq != seq) return;
	int status = read_range(&req, g_files, g_file_size, MENU_BASE + 0x110000, g_menu_end);
	box->actual = req.actual;
	box->status = status;
	MemoryBarrier();
	box->ack = seq;
	static uint32_t reported;
	unsigned file = req.source >> 28;
	if (status || !(reported & (1u << file))) {
		LOG("HAN1 op %u file %u offset %u bytes %u/%u status %d", req.op, file, req.source & 0xfffffff,
		    req.actual, req.length, status);
		reported |= 1u << file;
	}
}

static DWORD WINAPI helper(void* unused)
{
	(void)unused;
	volatile uint8_t* box = g_zeros + 0xfca0;
	uint64_t served = 0;
	for (;; Sleep(1)) {
		serve_range((volatile RangeRequest*)(g_zeros + 0xfc78));
		uint8_t hdr[0x80], hdr2[0x80];
		memcpy(hdr, (void*)box, sizeof(hdr));
		uint32_t magic, seq1, seq2, file, count;
		memcpy(&magic, hdr, 4);
		memcpy(&seq1, hdr + 4, 4);
		memcpy(&seq2, hdr + 8, 4);
		if (magic != 0x31544448u || (seq1 & 1) || seq1 == seq2) continue;
		memcpy(hdr2, (void*)box, sizeof(hdr2));
		if (memcmp(hdr, hdr2, sizeof(hdr))) continue;
		memcpy(&file, hdr + 0xc, 4);
		memcpy(&count, hdr + 0x18, 4);
		uint64_t dest_base;
		memcpy(&dest_base, hdr + 0x10, 8);
		int32_t status = file < 4 && g_files[file] && count <= 16 ? 0 : -22;
		for (uint32_t i = 0; !status && i < count; ++i) {
			uint32_t page;
			uint16_t slot;
			memcpy(&page, hdr + 0x20 + 4 * i, 4);
			memcpy(&slot, hdr + 0x60 + 2 * i, 2);
			uint64_t dest = dest_base + ((uint64_t)slot << 9), off = (uint64_t)page << 9;
			if (dest < MENU_BASE || dest > g_menu_end - 0x200 || off >= g_file_size[file]) {
				status = -22;
				break;
			}
			size_t n = g_file_size[file] - off < 0x200 ? g_file_size[file] - off : 0x200;
			memset((void*)dest, 0, 0x200);
			memcpy((void*)dest, g_files[file] + off, n);
		}
		*(volatile int32_t*)(box + 0x1c) = status;
		MemoryBarrier();
		*(volatile uint32_t*)(box + 8) = seq1;
		if (status || served++ < 5) LOG("helper: request %u file %u pages %u status %d", seq1, file, count, status);
	}
}

/* ---- install ------------------------------------------------------------------------------------------------ */

static int patch(void* at, const void* bytes, size_t n)
{
	DWORD old;
	if (!VirtualProtect(at, n, PAGE_EXECUTE_READWRITE, &old)) return 0;
	memcpy(at, bytes, n);
	VirtualProtect(at, n, old, &old);
	FlushInstructionCache(GetCurrentProcess(), at, n);
	return 1;
}

static void* alloc_at(uintptr_t a, size_t n) { return VirtualAlloc((void*)a, n, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE); }

static uint8_t* alloc_near(uintptr_t target, size_t n)
{
	for (uintptr_t a = (target & ~0xffffull) - 0x10000; a > target - 0x70000000; a -= 0x10000) {
		void* p = alloc_at(a, n);
		if (p) return p;
	}
	return NULL;
}

static HMODULE find_title(void)
{
	HMODULE found = NULL;
	HANDLE snap = CreateToolhelp32Snapshot(TH32CS_SNAPMODULE, GetCurrentProcessId());
	if (snap == INVALID_HANDLE_VALUE) return NULL;
	MODULEENTRY32W me = {.dwSize = sizeof(me)};
	for (BOOL ok = Module32FirstW(snap, &me); ok; ok = Module32NextW(snap, &me))
		if (_wcsnicmp(me.szModule, L"larp-image-", 11) == 0) {
			found = me.hModule;
			break;
		}
	CloseHandle(snap);
	return found;
}

/* Maps menu.so at MENU_BASE and applies patch.bin. Returns 0 on failure. */
static int map_menu(void)
{
	size_t n, pn;
	uint8_t* f = read_file("menu.so", &n);
	uint8_t* pb = read_file("patch.bin", &pn);
	if (!f || !pb || pn < 148 || memcmp(pb, "LPC7", 4)) {
		LOG("leonida-v06\\menu.so or patch.bin missing or incompatible, rebuild with LEONIDA_ELF");
		return 0;
	}
	uint64_t phoff = *(uint64_t*)(f + 32);
	uint16_t phnum = *(uint16_t*)(f + 56);
	uint64_t top = 0, dyn = 0;
	for (int i = 0; i < phnum; ++i) {
		uint32_t* ph = (uint32_t*)(f + phoff + 56 * i);
		uint64_t vaddr = *(uint64_t*)(ph + 4), memsz = *(uint64_t*)(ph + 10);
		if (ph[0] == 1 && vaddr + memsz > top) top = vaddr + memsz;
		if (ph[0] == 2) dyn = vaddr;
	}
	size_t span = (top + 0xffff) & ~0xffffull;
	if ((uintptr_t)alloc_at(MENU_BASE, span) != MENU_BASE || MENU_BASE + span > CAVE_BASE) {
		LOG("cannot map the menu at %llx (span %zx)", MENU_BASE, span);
		return 0;
	}
	for (int i = 0; i < phnum; ++i) {
		uint32_t* ph = (uint32_t*)(f + phoff + 56 * i);
		if (ph[0] == 1) memcpy((void*)(MENU_BASE + *(uint64_t*)(ph + 4)), f + *(uint64_t*)(ph + 2), *(uint64_t*)(ph + 8));
	}
	g_menu_end = MENU_BASE + top;
	uint64_t relr = 0, relrsz = 0;
	for (uint64_t* d = (uint64_t*)(MENU_BASE + dyn); d[0]; d += 2) {
		if (d[0] == 36) relr = d[1];
		if (d[0] == 35) relrsz = d[1];
	}
	uint64_t where = 0, nrel = 0;
	for (uint64_t i = 0; i < relrsz / 8; ++i) {
		uint64_t e = ((uint64_t*)(MENU_BASE + relr))[i];
		if (!(e & 1)) {
			*(uint64_t*)(MENU_BASE + e) += MENU_BASE;
			where = e + 8, ++nrel;
		} else {
			for (uint64_t bits = e >> 1, b = 0; bits; ++b, bits >>= 1)
				if (bits & 1) *(uint64_t*)(MENU_BASE + where + b * 8) += MENU_BASE, ++nrel;
			where += 63 * 8;
		}
	}

	uint8_t* p = pb + 4;
	memcpy(&L, p, sizeof(L));
	p += 16 * 8;
	uint32_t npatch, ncave, nlow, nreloc;
	memcpy(&npatch, p, 4), memcpy(&ncave, p + 4, 4), memcpy(&nlow, p + 8, 4), memcpy(&nreloc, p + 12, 4);
	p += 16;
	uint8_t* patches = p;
	for (uint32_t i = 0; i < npatch; ++i) p += 6 + *(uint16_t*)(p + 4);
	uint8_t* cave = alloc_at(CAVE_BASE, (ncave + 0xfff) & ~0xfffu);
	/* the low block must sit below 4 GiB (mov r32, imm32) and above 0x400000 (native constants are thunk - 0x400000) */
	MEMORY_BASIC_INFORMATION m;
	for (uintptr_t a = 0x1000000; !g_low && a < 0xfff00000 && VirtualQuery((void*)a, &m, sizeof(m)); a = (uintptr_t)m.BaseAddress + m.RegionSize) {
		uintptr_t start = ((uintptr_t)m.BaseAddress + 0xffff) & ~0xffffull;
		if (m.State == MEM_FREE && start + LOW_SIZE <= (uintptr_t)m.BaseAddress + m.RegionSize && start + LOW_SIZE < 0xffff0000)
			g_low = (uintptr_t)alloc_at(start, LOW_SIZE);
	}
	if (!g_low) {
		size_t big = 0;
		uintptr_t at = 0;
		for (uintptr_t a = 0x10000; a < 0x100000000 && VirtualQuery((void*)a, &m, sizeof(m)); a = (uintptr_t)m.BaseAddress + m.RegionSize)
			if (m.State == MEM_FREE && m.RegionSize > big) big = m.RegionSize, at = (uintptr_t)m.BaseAddress;
		LOG("no free 0x%x bytes below 4 GiB; largest free region %p + 0x%zx", LOW_SIZE, (void*)at, big);
	}
	g_zero = (uintptr_t)VirtualAlloc(NULL, ZERO_SIZE, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
	if (!cave || !g_low || !g_zero || nlow > LOW_SIZE) {
		LOG("cannot allocate caves (%p) or low block (%p)", cave, (void*)g_low);
		return 0;
	}
	memcpy(cave, p, ncave), p += ncave;
	memcpy((void*)g_low, p, nlow), p += nlow;
	for (uint32_t i = 0; i < nreloc; ++i, p += 16) {
		uint8_t w = p[0], t = p[1];
		uint32_t off;
		uint64_t v;
		memcpy(&off, p + 4, 4), memcpy(&v, p + 8, 8);
		uint8_t* at = (uint8_t*)(w == 0 ? MENU_BASE : w == 1 ? CAVE_BASE : g_low) + off;
		uint64_t val = t == 2 ? g_game + v : t == 5 ? g_zero + v : g_low + v - (t == 1 || t == 4 ? 0x400000 : 0);
		if (t == 6) {
			if (v < 1 || v > 6 || w != 2) {
				LOG("Unknown Win64 adapter %llu", (unsigned long long)v);
				return 0;
			}
			const uintptr_t adapters[] = {0, (uintptr_t)pc_create_vehicle, (uintptr_t)pc_label,
			                              (uintptr_t)pc_wanted, (uintptr_t)pc_model, (uintptr_t)pc_request_model,
			                              (uintptr_t)pc_object};
			val = adapters[v];
		}
		if (t <= 1) *(uint32_t*)at = (uint32_t)val;
		else *(uint64_t*)at = val;
	}
	for (uint32_t i = 0; i < npatch; ++i) {
		uint32_t off = *(uint32_t*)patches;
		uint16_t len = *(uint16_t*)(patches + 4);
		memcpy((void*)(MENU_BASE + off), patches + 6, len);
		patches += 6 + len;
	}
	FlushInstructionCache(GetCurrentProcess(), (void*)MENU_BASE, span);
	LOG("menu mapped: %llu relocations, %u patches, cave %u, low %p (%u), %u fixups", (unsigned long long)nrel, npatch,
	    ncave, (void*)g_low, nlow, nreloc);
	return 1;
}

static DWORD WINAPI install(void* unused)
{
	(void)unused;
	HMODULE title;
	while (!(title = find_title())) Sleep(10);
	g_game = (uintptr_t)title;
	LOG("title at %p", (void*)g_game);
	uintptr_t* slot = (uintptr_t*)(g_game + X_ONACQUIRE_SLOT);
	while (*slot != g_game + X_ONACQUIRE_ORIG) Sleep(100);
	while (!*(volatile uintptr_t*)(g_game + X_HUD_OBJECT)) Sleep(250);
	LOG("game ready");

	if (!alloc_at(CTRL_BASE, CTRL_SIZE) || !map_menu()) return 1;
	static const char* names[4] = {"anims.bin", "data.bin", "spawn.bin", "lhm.bin"};
	for (int i = 0; i < 4; ++i) g_files[i] = read_file(names[i], &g_file_size[i]);

	/* the menu's thread check (fs:-0x180, PS5 TLS) -> always the script thread: we only call it from there */
	static const uint8_t want[] = {0x64, 0x48, 0x8b, 0x1c, 0x25, 0, 0, 0, 0};
	uint8_t* g = (uint8_t*)(MENU_BASE + L.entry + 0x22);
	if (L.guard == L.entry + 0x4a && !memcmp(g, want, sizeof(want))) {
		uint8_t jmp[4] = {0xb0, 0x01, 0xeb, (uint8_t)(L.guard + 0xb - (L.entry + 0x22 + 4))}; /* mov al,1; jmp past setnz */
		memcpy(g, jmp, 4);
	} else
		LOG("warn: thread check not found");

	/* imports */
	*(void**)(MENU_BASE + L.impA) = (void*)imp_gettimeofday;
	*(void**)(MENU_BASE + L.impB) = (void*)imp_utc_to_local;
	void* imps[7] = {imp_open, imp_write, imp_close, imp_mkdir, imp_rename, imp_lseek, imp_read};
	memcpy((void*)(MENU_BASE + L.impTable), imps, sizeof(imps));
	char dir[MAX_PATH];
	snprintf(dir, sizeof(dir), "%sleonida-v06\\data", g_dir);
	_mkdir(dir);

	/* state block, zero region, control page (Kyty Install) */
	g_block = VirtualAlloc(NULL, 0x4000, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
	g_zeros = VirtualAlloc(NULL, 0x10000, MEM_RESERVE | MEM_COMMIT, PAGE_READWRITE);
	memcpy(g_block, "BBSMENL2", 8);
	*(uint64_t*)(g_block + 0x10) = 0; /* game base: PS5 base-relative operands were rewritten to absolute */
	*(uint64_t*)(g_block + 0x20) = MENU_BASE;
	*(uint64_t*)(g_block + 0x30) = (uint64_t)pc_pad_read;
	*(uint64_t*)(g_block + 0x38) = g_low + L.acq_orig;
	*(void**)(CTRL_BASE + 0x800) = g_zeros;
	*(uint32_t*)(CTRL_BASE + 0x83c) = 1;
	*(uint32_t*)(g_zeros + 0xfc50) = 0x31464f48u; /* HOF1 */
	*(uint32_t*)(g_zeros + 0xfc78) = 0x314e4148u; /* HAN1 */
	*(uint32_t*)(g_zeros + 0xfca0) = 0x31544448u; /* HDT1 */
	*(void**)(MENU_BASE + L.flag) = g_block;
	CloseHandle(CreateThread(NULL, 0, helper, NULL, 0, NULL));

	/* hooks: chain slots hold what the menu calls as "original" (SysV) */
	*(uint64_t*)(MENU_BASE + L.chain[0]) = (uint64_t)pc_pad_read;
	*(uint64_t*)(MENU_BASE + L.chain[1]) = 0; /* pc_image handles the Xbox ABI directly */
	*(uint64_t*)(MENU_BASE + L.chain[2]) = g_low + L.acq_orig;
	for (int i = 0; i < 3; ++i) *(uint64_t*)(g_low + LOW_FAKESLOT + 8 * i) = MENU_BASE + L.ours[i]; /* what its watchdog reads */

	/* script entry stub, as the PS5 loader lays it out: the menu reads its page from the return address */
	uint8_t* page = VirtualAlloc(NULL, 0x10000, MEM_RESERVE | MEM_COMMIT, PAGE_EXECUTE_READWRITE);
	static const uint8_t stub[] = {0x57, 0xff, 0x15, 0x39, 0, 0, 0, 0x5f, 0xc3}; /* push rdi; call [rip+0x39]; pop rdi; ret */
	memcpy(page, stub, sizeof(stub));
	*(uint64_t*)(page + 0x40) = MENU_BASE + L.entry;
	g_entry_stub = (Entry)page;

	uintptr_t* image_slot = (uintptr_t*)(g_game + X_IMAGE_SLOT);
	uintptr_t image_hook = (uintptr_t)pc_image;
	if (*image_slot != g_game + X_IMAGE_ORIG || !patch(image_slot, &image_hook, sizeof(image_hook))) {
		LOG("HUD blur disabled: image loader slot unavailable");
		*(uintptr_t*)(g_low + LOW_FAKESLOT + 8) = 0;
	}

	uintptr_t hook = (uintptr_t)pc_acq;
	if (!patch(slot, &hook, 8)) LOG("OnAcquire slot write failed");

	uint8_t* site = (uint8_t*)(g_game + X_PPID_LOCK_CALL);
	uint8_t* tramp = alloc_near(g_game, 0x1000);
	if (!tramp || site[0] != 0xe8 || (uintptr_t)(site + 5 + *(int32_t*)(site + 1)) != g_game + X_NATIVE_LOCK) {
		LOG("PLAYER_PED_ID lock call not found");
		return 1;
	}
	static const uint8_t t[] = {0x51, 0x48, 0x83, 0xec, 0x20, 0xff, 0x15, 0x35, 0, 0, 0, 0x48,
	                            0x83, 0xc4, 0x20, 0x59, 0xff, 0x25, 0x32, 0, 0, 0};
	memcpy(tramp, t, sizeof(t));
	*(uintptr_t*)(tramp + 0x40) = (uintptr_t)pc_script_tick;
	*(uintptr_t*)(tramp + 0x48) = g_game + X_NATIVE_LOCK;
	int32_t rel = (int32_t)((intptr_t)tramp - (intptr_t)(site + 5));
	patch(site + 1, &rel, 4);
	LOG("Leonida v0.6 installed: F4 or F8 (R3 + right) opens the menu");

	/* HUD detection and missing-function report */
	uint8_t seen_bits[0x800] = {0};
	uint8_t seen_calls[1024] = {0};
	volatile uint8_t* calls = (volatile uint8_t*)(g_low + LOW_TRACE);
	uint32_t n_calls = (uint32_t)L.reserved;
	LOG("coverage %08x count %u", (unsigned)(L.reserved >> 32), n_calls);
	for (;; Sleep(2000)) {
		uintptr_t list = rd(g_game + X_HUD_LIST), entries = list ? rd(list + 0x20) : 0;
		uint32_t count = list && readable(list + 0x1c, 4) ? *(uint32_t*)(list + 0x1c) : 0;
		for (uint32_t i = 0; entries && i < count && i < 64; ++i) {
			uintptr_t obj = rd(rd(entries + 8 * i) + 0x1348);
			if (obj) consider(obj);
		}
		pick_hud();
		for (unsigned i = 0; i < n_calls && i < sizeof(seen_calls); ++i) {
			uint8_t hit = calls[2*i] | (calls[2*i + 1] << 1);
			if (hit != seen_calls[i]) {
				LOG("coverage call %u state %u", i, hit);
				seen_calls[i] = hit;
			}
		}
		uint8_t* bits = (uint8_t*)(g_low + LOW_MISSBITS);
		for (int i = 0; i < 0x800; ++i)
			if (bits[i] & ~seen_bits[i]) {
				for (int b = 0; b < 8; ++b)
					if ((bits[i] & ~seen_bits[i]) >> b & 1) LOG("missing game function called: stub %d (see patch.json)", i * 8 + b);
				seen_bits[i] = bits[i];
			}
	}
	return 0;
}

BOOL WINAPI DllMain(HINSTANCE self, DWORD reason, void* reserved)
{
	(void)reserved;
	if (reason != DLL_PROCESS_ATTACH) return TRUE;
	DisableThreadLibraryCalls(self);
	DWORD n = GetModuleFileNameA(self, g_dir, MAX_PATH - 64);
	while (n && g_dir[n - 1] != '\\' && g_dir[n - 1] != '/') --n;
	g_dir[n] = 0;
	snprintf(g_log_path, sizeof(g_log_path), "%sleonida-v06.log", g_dir);

	char exe[MAX_PATH];
	n = GetModuleFileNameA(NULL, exe, MAX_PATH);
	const char* base = exe;
	for (DWORD i = 0; i < n; ++i)
		if (exe[i] == '\\' || exe[i] == '/') base = exe + i + 1;
	if (_stricmp(base, "larp.exe") != 0) return TRUE;

	HMODULE x = LoadLibraryA("xinput1_4.dll");
	if (!x) x = LoadLibraryA("xinput1_3.dll");
	if (x) g_xinput = (void*)GetProcAddress(x, "XInputGetState");
	QueryPerformanceFrequency(&g_freq);
	LOG("LeonidaPC v0.6 loaded");
	CloseHandle(CreateThread(NULL, 0, install, NULL, 0, NULL));
	return TRUE;
}
