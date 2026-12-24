/*
 * Runs right before what's started over USB recovery: a Linux, or Ottocast's OP-TEE. A hang ends in
 * USB recovery again: Ottocast's first startup stage goes there when it finds the mark. The first
 * program has to keep the watchdog fed, and clear the mark once everything works.
 */

/* Read in Ottocast's first startup stage */
#define RECOVERY_REGISTER	0x07000108
#define RECOVERY_MARK		0x5aa5a55a

/* V833/V831 datasheet 1.0, chapter 3.6.6: its control register, then what it does and for how long */
#define WATCHDOG		0x030090b0
#define WATCHDOG_CONFIG		4
#define WATCHDOG_MODE		8

#define ACTLR_SMP		(1 << 6)

/* V831 datasheet 1.0, chapters 3.3.3 and 3.3.5 */
#define CLOCKS		0x03001000
#define PLL_CPUX	0x000
#define PLL_PERI0	0x020
#define PLL_CPUX_TUN	0x400
#define CPUX_AXI	0x500
#define AHB		0x510
#define AHB3		0x51c
#define APB1		0x520
#define FROM_PLL	(3 << 24)
#define LOCK_ENABLE	(1 << 29)
#define LOCKED		(1 << 28)

/* The same datasheet, chapter 11.6 */
#define PINS		0x0300b000
#define PG_CONFIG	0x0d8
#define PH_CONFIG_0	0x0fc
#define PH_CONFIG_1	0x100
#define PH_DATA		0x10c

	.arm
	.syntax	unified

	@ The divider comes first, so that nothing ever runs too fast
	.macro	divide register, divider
	ldr	r1, =\divider
	str	r1, [r0, #\register]
	orr	r1, r1, #FROM_PLL
	str	r1, [r0, #\register]
	.endm

	.macro	start_pll register, value
	ldr	r1, =\value
	str	r1, [r0, #\register]
	orr	r1, r1, #LOCK_ENABLE
	str	r1, [r0, #\register]
1:	ldr	r1, [r0, #\register]
	tst	r1, #LOCKED
	beq	1b
	.endm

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
	@ processors
	mrc	p15, 0, r0, c1, c0, 1
	orr	r0, r0, #ACTLR_SMP
	mcr	p15, 0, r0, c1, c0, 1

	@ USB recovery leaves the processor and most buses at 24 MHz. From flash, Ottocast's startup
	@ has sped them up by then
	ldr	r0, =CLOCKS

	@ The range Ottocast's first startup stage picks, June 2025
	ldr	r1, [r0, #PLL_CPUX_TUN]
	bic	r1, r1, #(7 << 28)
	orr	r1, r1, #(1 << 28)
	str	r1, [r0, #PLL_CPUX_TUN]

	@ 816 MHz, the fastest Ottocast's Linux runs the processor, and 600 MHz, the only speed the
	@ datasheet allows for the second
	start_pll PLL_CPUX, 0x8a002100
	start_pll PLL_PERI0, 0x88003100

	@ They can be used 20 microseconds later, which is 480 steps at 24 MHz
	mov	r1, #480
2:	subs	r1, r1, #1
	bne	2b

	@ A third of 816 MHz for the processor's bus, 200 MHz for two of the others and 100 for the last
	divide	CPUX_AXI, 0x302
	divide	AHB, 0x2
	divide	AHB3, 0x2
	divide	APB1, 0x102

	@ The radio's pins as Ottocast's U-Boot leaves them, read on the dongle: its power and its
	@ Bluetooth are off, and its data lines are low
	ldr	r0, =PINS
	mov	r1, #0x30
	str	r1, [r0, #PH_DATA]
	ldr	r1, =0x77111111
	str	r1, [r0, #PG_CONFIG]
	ldr	r1, =0x71111111
	str	r1, [r0, #PH_CONFIG_0]
	ldr	r1, =0x77777551
	str	r1, [r0, #PH_CONFIG_1]

	ldr	pc, =LINUX
