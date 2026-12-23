/*
 * Starts Ottocast's OP-TEE as their first startup stage does, with nothing left on of what xfel turned on. OP-TEE
 * goes on to U-Boot
 */

	.arm

	mrc	p15, 0, r0, c1, c0, 0
	@ The instruction cache, the data cache, strict alignment and the MMU
	bic	r0, r0, #(1 << 12)
	bic	r0, r0, #7
	mcr	p15, 0, r0, c1, c0, 0
	isb
	mov	r0, #0
	mcr	p15, 0, r0, c7, c5, 0
	mcr	p15, 0, r0, c7, c5, 6
	dsb
	isb

	ldr	r0, =OPTEE
	ldr	r1, =U_BOOT
	ldr	r2, =DESCRIPTION
	mov	r3, r2
	mov	lr, r1
	bx	r0

	.ltorg
