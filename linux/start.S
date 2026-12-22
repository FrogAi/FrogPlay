/* SPDX-License-Identifier: GPL-2.0 */
/*
 * Runs in front of Linux, so that a hang ends in USB recovery: Ottocast's first startup stage goes
 * there when it finds the mark. The first program has to keep the watchdog fed, and clear the mark
 * once everything works.
 */

/* Read in Ottocast's first startup stage */
#define RECOVERY_REGISTER	0x07000108
#define RECOVERY_MARK		0x5aa5a55a

/* V833/V831 datasheet 1.0, chapter 3.6.6: its control register, then what it does and for how long */
#define WATCHDOG		0x030090b0
#define WATCHDOG_CONFIG		4
#define WATCHDOG_MODE		8

#define ACTLR_SMP		(1 << 6)

	.arm

	ldr	r0, =RECOVERY_REGISTER
	ldr	r1, =RECOVERY_MARK
	str	r1, [r0]

	@ Restarts the whole chip after 16 seconds, the longest it can wait. They begin with the last
	@ write, which needs the key 0xa57
	ldr	r0, =WATCHDOG
	mov	r1, #1
	str	r1, [r0, #WATCHDOG_CONFIG]
	mov	r1, #0xb1
	str	r1, [r0, #WATCHDOG_MODE]
	ldr	r1, =0x14af
	str	r1, [r0]

	@ Without it a Cortex-A7 caches no data, and Linux sets it only when it's built for several
	@ processors. Behind Ottocast's U-Boot, their OP-TEE has set it already
	mrc	p15, 0, r0, c1, c0, 1
	tst	r0, #ACTLR_SMP
	orreq	r0, r0, #ACTLR_SMP
	mcreq	p15, 0, r0, c1, c0, 1

	b	zimage

	.ltorg

	@ zImage goes right behind this
	.balign	64
zimage:
