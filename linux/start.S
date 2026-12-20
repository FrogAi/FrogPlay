/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Runs in front of Linux, so that a Linux that hangs ends in USB recovery. The first program Linux
 * starts has to keep the watchdog fed, and to clear the mark once everything works.
 */

#define RECOVERY_MARK		0x5aa5a55a
#define RECOVERY_REGISTER	0x07000108
/* V831 datasheet 1.0, chapters 3.6.6.12 to 3.6.6.14 */
#define WATCHDOG		0x030090b0
#define WATCHDOG_CONFIG		0x4
#define WATCHDOG_MODE		0x8

	.arm
	.syntax	unified

	ldr	r0, =RECOVERY_REGISTER
	ldr	r1, =RECOVERY_MARK
	str	r1, [r0]

	@ Restarts the whole chip after 16 seconds, the longest it can wait
	ldr	r0, =WATCHDOG
	mov	r1, #1
	str	r1, [r0, #WATCHDOG_CONFIG]
	mov	r1, #(0xb << 4 | 1)
	str	r1, [r0, #WATCHDOG_MODE]
	ldr	r1, =(0xa57 << 1 | 1)
	str	r1, [r0]

	@ Without its SMP bit the Cortex-A7 caches no data, and Linux leaves it to whatever starts Linux
	mrc	p15, 0, r0, c1, c0, 1
	tst	r0, #(1 << 6)
	orreq	r0, r0, #(1 << 6)
	mcreq	p15, 0, r0, c1, c0, 1

	b	zimage

	.ltorg
	.align	6
zimage:
