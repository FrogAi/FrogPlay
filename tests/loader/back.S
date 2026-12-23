/*
 * Goes in front of a copy's Linux on the dongle. It puts the recovery mark back, which the loader has just
 * taken away, so that every start ends in USB recovery, where the PC reads how it went. It also leaves
 * behind which of the processor's two worlds this is: 1 for the secure one, and 0 for the other
 */

/* From Arm's GICv2 specification, at the place that the V833/V831 datasheet 1.0 gives in chapter 3.1:
   the secure world alone can read and write it */
#define GICD_IGROUPR0	0x03021080

	.arm

	ldr	r0, =CLOCK_CHIP
	ldr	r1, =0x5aa5a55a
	str	r1, [r0, #8]

	ldr	r1, =GICD_IGROUPR0
	ldr	r2, [r1]
	mvn	r3, r2
	str	r3, [r1]
	ldr	r4, [r1]
	str	r2, [r1]
	eors	r4, r4, r2
	movne	r4, #1
	str	r4, [r0, #WORLD]
	b	copy

	.ltorg
	.balign	64
copy:
