// Test driver for harness/test-dsmos.sh: links mldr's dsmos.c and mldr_blowfish.c.
// Usage: test-dsmos init            (key from DARLING_DSMOS_KEY, may be unset)
//        test-dsmos finder <file>   (key from DARLING_DSMOS_KEY; Finder fat file with the x86_64 slice at 0x4000)
// The key is never printed.
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

#include "dsmos.h"

static int read_page(const char* path, long off, unsigned char* page)
{
	FILE* f = fopen(path, "rb");
	if (!f)
		return -1;
	int ok = fseek(f, off, SEEK_SET) == 0 && fread(page, 1, MLDR_DSMOS_PAGE_SIZE, f) == MLDR_DSMOS_PAGE_SIZE;
	fclose(f);
	return ok ? 0 : -1;
}

int main(int argc, char** argv)
{
	const char* key = getenv(MLDR_DSMOS_KEY_ENV);
	int rc = mldr_dsmos_init(key, key ? strlen(key) : 0);

	if (argc == 2 && strcmp(argv[1], "init") == 0)
	{
		puts(rc == 0 ? "ok" : rc == -ENOKEY ? "ENOKEY" : rc == -EINVAL ? "EINVAL" : rc == -EKEYREJECTED ? "EKEYREJECTED" : "error");
		return rc == 0 ? 0 : 1;
	}
	if (argc == 3 && strcmp(argv[1], "finder") == 0)
	{
		static const unsigned char prologue[] = {0x55, 0x48, 0x89, 0xe5, 0x41, 0x56, 0x53, 0xe8};
		unsigned char page[MLDR_DSMOS_PAGE_SIZE];
		int bad = 0;

		if (rc != 0)
		{
			puts("key check failed");
			return 1;
		}
		if (read_page(argv[2], 0x4000 + 0x3000, page) != 0)
			return 2;
		mldr_dsmos_decrypt_page(page);
		for (size_t i = 0; i < sizeof(page); i++)
			bad += page[i] != 0;
		printf("slice page 0x3000: %s\n", bad ? "NOT all zeros" : "all zeros");
		int fail = bad != 0;

		if (read_page(argv[2], 0x4000 + 0x16e000, page) != 0)
			return 2;
		mldr_dsmos_decrypt_page(page);
		int match = memcmp(page + 0x135, prologue, sizeof(prologue)) == 0;
		printf("slice page 0x16e000 offset 0x135: %s\n", match ? "prologue 55 48 89 e5 41 56 53 e8" : "MISMATCH");
		return fail || !match;
	}
	fprintf(stderr, "usage: test-dsmos init | finder <file>\n");
	return 2;
}
