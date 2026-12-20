// SPDX-License-Identifier: GPL-2.0
/*
 * A driver for Ottocast's Linux 4.9.118 that leaves the recovery mark in the chip's clock
 * registers, since that Linux gives programs no way to reach them. It only lives in memory.
 *
 * Built without that Linux's own headers, which Ottocast hasn't shared. The layout of struct module
 * is the one in their 8821cs.ko.
 */

#define EIO 5

/* The first startup stage starts USB recovery when this register holds this value */
#define RECOVERY_MARK 0x5AA5A55A
#ifndef RECOVERY_REGISTER
#define RECOVERY_REGISTER 0x07000108
#endif

struct module {
	char before_name[12];
	char name[60];
	char before_init[144];
	int (*init)(void);
	char after_init[100];
} __attribute__((aligned(64)));

_Static_assert(__builtin_offsetof(struct module, init) == 0xd8, "init moved");
_Static_assert(sizeof(struct module) == 0x140, "struct module changed size");

volatile unsigned int *ioremap(unsigned int address, unsigned int size);

static const char license[] __attribute__((section(".modinfo"), used)) = "license=GPL";
static const char vermagic[] __attribute__((section(".modinfo"), used)) =
	"vermagic=4.9.118 preempt ARMv7 thumb2 p2v8 ";

static int leave_mark(void)
{
	volatile unsigned int *mark = ioremap(RECOVERY_REGISTER, sizeof(*mark));

	if (!mark)
		return -EIO;

	*mark = RECOVERY_MARK;
	__asm__ volatile("dsb sy");

	if (*mark != RECOVERY_MARK)
		return -EIO;

	return 0;
}

struct module __this_module __attribute__((section(".gnu.linkonce.this_module"))) = {
	.name = "recovery_mark",
	.init = leave_mark,
};
