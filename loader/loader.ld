/* Where the V831 has what the loader uses (V833/V831 datasheet 1.0, chapter 3.1). The tests put them somewhere else */
PROVIDE(CLOCKS = 0x03001000);
PROVIDE(CLOCK_CHIP = 0x07000100);
PROVIDE(FLASH_PORT = 0x05010000);
PROVIDE(WATCHDOG = 0x030090a0);

ENTRY(start)

SECTIONS
{
	/* Where Ottocast's U-Boot puts it, behind the header it reads */
	. = 0x4007f840;

	.text : { *(.text.start) *(.text*) }
	.rodata : { *(.rodata*) }

	/* Nobody clears or fills these in before the loader runs */
	.data : { *(.data*) *(.bss*) }
	ASSERT(SIZEOF(.data) == 0, "The loader has to do without variables of its own")

	/DISCARD/ : { *(.ARM.exidx*) }
}
