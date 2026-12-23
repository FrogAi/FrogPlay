/* Stands in for a copy's Linux: it leaves its LETTER, and START's lower half when it has one, and restarts at once */
	.arm

	ldr	r0, =STARTED
	mov	r1, #LETTER
	str	r1, [r0]

#ifdef STATE
	ldr	r0, =CLOCK_CHIP
	ldrh	r1, =STATE
	strh	r1, [r0]
	mov	r1, #0
	str	r1, [r0, #8]
#endif

	@ In half a second, the shortest the watchdog can wait
	ldr	r0, =WATCHDOG
	mov	r1, #1
	str	r1, [r0, #0x18]
	ldr	r1, =0x14af
	str	r1, [r0, #0x10]
	b	.

	.ltorg
