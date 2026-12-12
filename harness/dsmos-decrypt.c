// Driver for harness/dsmos-decrypt.sh: links mldr's dsmos.c and mldr_blowfish.c.
// Usage: dsmos-decrypt <universal-or-thin Mach-O> <output>   (key from DARLING_DSMOS_KEY; never printed)
// Writes the x86_64 slice alone, with every SG_PROTECTED_VERSION_1 segment decrypted page by page (after the
// first MLDR_DSMOS_UNPROTECTED_SIZE bytes) and the protected flag cleared in its load command.
#include <errno.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "dsmos.h"

#define FAT_MAGIC 0xcafebabeU
#define FAT_MAGIC_64 0xcafebabfU
#define MH_MAGIC_64 0xfeedfacfU
#define CPU_TYPE_X86_64 0x01000007U
#define LC_SEGMENT_64 0x19U

static uint32_t be32(const unsigned char* p) { return (uint32_t)p[0] << 24 | p[1] << 16 | p[2] << 8 | p[3]; }
static uint64_t be64(const unsigned char* p) { return (uint64_t)be32(p) << 32 | be32(p + 4); }
static uint32_t le32(const unsigned char* p) { return (uint32_t)p[0] | p[1] << 8 | p[2] << 16 | (uint32_t)p[3] << 24; }
static uint64_t le64(const unsigned char* p) { return (uint64_t)le32(p) | (uint64_t)le32(p + 4) << 32; }

static int die(const char* msg)
{
	fprintf(stderr, "dsmos-decrypt: %s\n", msg);
	return 1;
}

int main(int argc, char** argv)
{
	if (argc != 3)
		return die("usage: dsmos-decrypt <input> <output>") + 1;
	const char* key = getenv(MLDR_DSMOS_KEY_ENV);
	int rc = mldr_dsmos_init(key, key ? strlen(key) : 0);
	if (rc != 0)
		return die(rc == -ENOKEY ? "DARLING_DSMOS_KEY is not set" : rc == -EINVAL ? "the key must be 64 characters" : "the key check failed");

	FILE* f = fopen(argv[1], "rb");
	if (!f || fseek(f, 0, SEEK_END) != 0)
		return die("cannot open the input");
	long size = ftell(f);
	if (size < 32 || fseek(f, 0, SEEK_SET) != 0)
		return die("the input is too small");
	unsigned char* file = malloc((size_t)size);
	if (!file || fread(file, 1, (size_t)size, f) != (size_t)size)
		return die("cannot read the input");
	fclose(f);

	uint64_t off = 0, len = (uint64_t)size;
	uint32_t magic = be32(file);
	if (magic == FAT_MAGIC || magic == FAT_MAGIC_64)
	{
		int is64 = magic == FAT_MAGIC_64;
		uint32_t n = be32(file + 4), esz = is64 ? 32 : 20;
		int found = 0;
		if (n > 64 || 8 + (uint64_t)n * esz > (uint64_t)size)
			return die("malformed fat header");
		for (uint32_t i = 0; i < n && !found; i++)
		{
			const unsigned char* e = file + 8 + (size_t)i * esz;
			if (be32(e) != CPU_TYPE_X86_64)
				continue;
			off = is64 ? be64(e + 8) : be32(e + 8);
			len = is64 ? be64(e + 16) : be32(e + 12);
			found = 1;
		}
		if (!found)
			return die("no x86_64 slice");
	}
	else if (le32(file) != MH_MAGIC_64 || le32(file + 4) != CPU_TYPE_X86_64)
		return die("not a fat file or a thin x86_64 Mach-O");
	if (off > (uint64_t)size || len > (uint64_t)size - off || len < 32)
		return die("slice lies outside the file");

	unsigned char* s = file + off;
	if (le32(s) != MH_MAGIC_64 || le32(s + 4) != CPU_TYPE_X86_64)
		return die("slice header is not an x86_64 Mach-O");
	uint32_t ncmds = le32(s + 16), sizeofcmds = le32(s + 20);
	if (32 + (uint64_t)sizeofcmds > len)
		return die("load commands exceed the slice");

	uint64_t pos = 32, total = 0;
	for (uint32_t i = 0; i < ncmds; i++)
	{
		if (pos + 8 > 32 + (uint64_t)sizeofcmds)
			return die("load command overruns the command area");
		unsigned char* c = s + pos;
		uint32_t cmd = le32(c), cmdsize = le32(c + 4);
		if (cmdsize < 8 || pos + cmdsize > 32 + (uint64_t)sizeofcmds)
			return die("malformed load command size");
		if (cmd == LC_SEGMENT_64)
		{
			if (cmdsize < 72)
				return die("short LC_SEGMENT_64");
			uint64_t fileoff = le64(c + 40), filesize = le64(c + 48);
			uint32_t flags = le32(c + 68);
			if (flags & MLDR_SG_PROTECTED_VERSION_1)
			{
				char name[17] = {0};
				memcpy(name, c + 8, 16);
				if (fileoff > len || filesize > len - fileoff)
					return die("protected segment lies outside the slice");
				uint64_t start = fileoff + MLDR_DSMOS_UNPROTECTED_SIZE, end = fileoff + filesize, pages = 0, p;
				for (p = start; p + MLDR_DSMOS_PAGE_SIZE <= end; p += MLDR_DSMOS_PAGE_SIZE, pages++)
					mldr_dsmos_decrypt_page(s + p);
				printf("%s: slice offsets 0x%llx..0x%llx, %llu pages decrypted, %llu tail bytes untouched\n", name,
				       (unsigned long long)start, (unsigned long long)p, (unsigned long long)pages,
				       (unsigned long long)(end > p ? end - p : 0));
				total += pages;
				c[68] = (unsigned char)(flags & ~MLDR_SG_PROTECTED_VERSION_1);
				c[69] = (unsigned char)((flags & ~MLDR_SG_PROTECTED_VERSION_1) >> 8);
				c[70] = (unsigned char)((flags & ~MLDR_SG_PROTECTED_VERSION_1) >> 16);
				c[71] = (unsigned char)((flags & ~MLDR_SG_PROTECTED_VERSION_1) >> 24);
			}
		}
		pos += cmdsize;
	}
	printf("total pages decrypted: %llu\n", (unsigned long long)total);
	FILE* out = fopen(argv[2], "wb");
	if (!out || fwrite(s, 1, (size_t)len, out) != (size_t)len || fclose(out) != 0)
		return die("cannot write the output");
	return 0;
}
