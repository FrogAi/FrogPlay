/*
 * Stands in for a copy's Linux while the loader is tried on the dongle: it says that it ran, in START's lower half as
 * Linux does, and restarts into USB recovery at once
 */

/* The clock chip's words, from loader/main.rs */
#define FINE		3
#define RECOVERY	8
#define RECOVERY_MARK	0x5aa5a55a

/* The watchdog's, from the V833/V831 datasheet 1.0, chapter 3.6.6 */
#define CONTROL		0x10
#define MODE		0x18

	.arm

	ldr	r0, =CLOCK_CHIP
	ldr	r1, [r0]
	orr	r1, r1, #FINE
	str	r1, [r0]
	ldr	r1, =RECOVERY_MARK
	str	r1, [r0, #RECOVERY]

	@ In half a second, the shortest it can wait
	ldr	r0, =WATCHDOG
	mov	r1, #1
	str	r1, [r0, #MODE]
	ldr	r1, =0x14af
	str	r1, [r0, #CONTROL]
	b	.

	.ltorg
