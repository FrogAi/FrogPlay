// SPDX-License-Identifier: GPL-2.0
/*
 * Clocks and resets of the Allwinner V831, for the blocks the dongle uses.
 *
 * Copyright (c) 2026 FrogAi
 *
 * Register layout from the V833/V831 datasheet 1.0, chapter 3.3.
 *
 * I2C3 is left out on purpose: the copy-protection chip sits on it, and nothing
 * may talk to that chip.
 */

#include <linux/clk-provider.h>
#include <linux/io.h>
#include <linux/module.h>
#include <linux/platform_device.h>

#include <dt-bindings/clock/sun8i-v831-ccu.h>
#include <dt-bindings/reset/sun8i-v831-ccu.h>

#include "ccu_common.h"
#include "ccu_reset.h"

#include "ccu_div.h"
#include "ccu_gate.h"
#include "ccu_mp.h"
#include "ccu_mult.h"
#include "ccu_mux.h"
#include "ccu_nkmp.h"

#define CLK_OSC12M		(CLK_BUS_OTG + 1)
#define CLK_PLL_CPUX		(CLK_BUS_OTG + 2)
#define CLK_PLL_PERIPH0		(CLK_BUS_OTG + 3)
#define CLK_PLL_PERIPH0_2X	(CLK_BUS_OTG + 4)
#define CLK_PSI_AHB1_AHB2	(CLK_BUS_OTG + 5)
#define CLK_AHB3		(CLK_BUS_OTG + 6)
#define CLK_APB2		(CLK_BUS_OTG + 7)
#define CLK_NUMBER		(CLK_APB2 + 1)

#define PLL_CPUX_REG		0x000
#define PLL_PERIPH0_REG		0x020
#define USB0_CLK_REG		0xa70

/* The datasheet gives 11 as the lowest factor the register takes, so 12 here */
static struct ccu_mult pll_cpux_clk = {
	.enable		= BIT(31),
	.lock		= BIT(28),
	.mult		= _SUNXI_CCU_MULT_MIN(8, 8, 12),
	.common		= {
		.reg		= PLL_CPUX_REG,
		.hw.init	= CLK_HW_INIT("pll-cpux", "osc24M",
					      &ccu_mult_ops,
					      CLK_SET_RATE_UNGATE),
	},
};

/* The datasheet wants the doubled output kept at 1.2 GHz */
static struct ccu_nkmp pll_periph0_clk = {
	.enable		= BIT(31),
	.lock		= BIT(28),
	.n		= _SUNXI_CCU_MULT_MIN(8, 8, 12),
	.m		= _SUNXI_CCU_DIV(1, 1),
	.p		= _SUNXI_CCU_DIV(0, 1),
	.fixed_post_div	= 2,
	.common		= {
		.reg		= PLL_PERIPH0_REG,
		.features	= CCU_FEATURE_FIXED_POSTDIV,
		.hw.init	= CLK_HW_INIT("pll-periph0", "osc24M",
					      &ccu_nkmp_ops,
					      CLK_SET_RATE_UNGATE),
	},
};

static CLK_FIXED_FACTOR_HW(pll_periph0_2x_clk, "pll-periph0-2x",
			   &pll_periph0_clk.common.hw, 1, 2, 0);

static CLK_FIXED_FACTOR_FW_NAME(osc12M_clk, "osc12M", "hosc", 2, 1, 0);

static const char * const cpux_parents[] = { "osc24M", "osc32k", "iosc",
					     "pll-cpux", "pll-periph0" };
static SUNXI_CCU_MUX(cpux_clk, "cpux", cpux_parents,
		     0x500, 24, 3, CLK_SET_RATE_PARENT | CLK_IS_CRITICAL);

static const char * const psi_ahb1_ahb2_parents[] = { "osc24M", "osc32k",
						      "iosc", "pll-periph0" };
static SUNXI_CCU_MP_WITH_MUX(psi_ahb1_ahb2_clk, "psi-ahb1-ahb2",
			     psi_ahb1_ahb2_parents, 0x510,
			     0, 2,	/* M */
			     8, 2,	/* P */
			     24, 2,	/* mux */
			     CLK_IS_CRITICAL);

static const char * const bus_parents[] = { "osc24M", "osc32k",
					    "psi-ahb1-ahb2", "pll-periph0" };
static SUNXI_CCU_MP_WITH_MUX(ahb3_clk, "ahb3", bus_parents, 0x51c,
			     0, 2,	/* M */
			     8, 2,	/* P */
			     24, 2,	/* mux */
			     0);

static SUNXI_CCU_MP_WITH_MUX(apb1_clk, "apb1", bus_parents, 0x520,
			     0, 2,	/* M */
			     8, 2,	/* P */
			     24, 2,	/* mux */
			     0);

static SUNXI_CCU_MP_WITH_MUX(apb2_clk, "apb2", bus_parents, 0x524,
			     0, 2,	/* M */
			     8, 2,	/* P */
			     24, 2,	/* mux */
			     0);

/* Runs from the memory clock, which the bootloader sets and Linux leaves alone */
static struct ccu_gate mbus_dma_clk = {
	.enable		= BIT(0),
	.common		= {
		.reg		= 0x804,
		.hw.init	= CLK_HW_INIT_NO_PARENT("mbus-dma",
							&ccu_gate_ops, 0),
	},
};

static SUNXI_CCU_GATE(bus_dma_clk, "bus-dma", "psi-ahb1-ahb2",
		      0x70c, BIT(0), 0);

static const char * const mmc_parents[] = { "osc24M", "pll-periph0-2x" };
static SUNXI_CCU_MP_WITH_MUX_GATE_POSTDIV(mmc1_clk, "mmc1", mmc_parents, 0x834,
					  0, 4,		/* M */
					  8, 2,		/* P */
					  24, 2,	/* mux */
					  BIT(31),	/* gate */
					  2,		/* post-div */
					  0);

static SUNXI_CCU_GATE(bus_mmc1_clk, "bus-mmc1", "ahb3", 0x84c, BIT(1), 0);

static SUNXI_CCU_GATE(bus_uart0_clk, "bus-uart0", "apb2", 0x90c, BIT(0), 0);
static SUNXI_CCU_GATE(bus_uart3_clk, "bus-uart3", "apb2", 0x90c, BIT(3), 0);

static SUNXI_CCU_GATE(bus_i2c2_clk, "bus-i2c2", "apb2", 0x91c, BIT(2), 0);

static const char * const spi_parents[] = { "osc24M", "pll-periph0" };
static SUNXI_CCU_MP_WITH_MUX_GATE(spi0_clk, "spi0", spi_parents, 0x940,
				  0, 4,		/* M */
				  8, 2,		/* P */
				  24, 3,	/* mux */
				  BIT(31),	/* gate */
				  0);

static SUNXI_CCU_GATE(bus_spi0_clk, "bus-spi0", "ahb3", 0x96c, BIT(0), 0);

static SUNXI_CCU_GATE(usb_ohci0_clk, "usb-ohci0", "osc12M",
		      USB0_CLK_REG, BIT(31), 0);
static SUNXI_CCU_GATE(usb_phy0_clk, "usb-phy0", "osc24M",
		      USB0_CLK_REG, BIT(29), 0);

static SUNXI_CCU_GATE(bus_ohci0_clk, "bus-ohci0", "ahb3", 0xa8c, BIT(0), 0);
static SUNXI_CCU_GATE(bus_ehci0_clk, "bus-ehci0", "ahb3", 0xa8c, BIT(4), 0);
static SUNXI_CCU_GATE(bus_otg_clk, "bus-otg", "ahb3", 0xa8c, BIT(8), 0);

static struct ccu_common *sun8i_v831_ccu_clks[] = {
	&pll_cpux_clk.common,
	&pll_periph0_clk.common,
	&cpux_clk.common,
	&psi_ahb1_ahb2_clk.common,
	&ahb3_clk.common,
	&apb1_clk.common,
	&apb2_clk.common,
	&mbus_dma_clk.common,
	&bus_dma_clk.common,
	&mmc1_clk.common,
	&bus_mmc1_clk.common,
	&bus_uart0_clk.common,
	&bus_uart3_clk.common,
	&bus_i2c2_clk.common,
	&spi0_clk.common,
	&bus_spi0_clk.common,
	&usb_ohci0_clk.common,
	&usb_phy0_clk.common,
	&bus_ohci0_clk.common,
	&bus_ehci0_clk.common,
	&bus_otg_clk.common,
};

static struct clk_hw_onecell_data sun8i_v831_hw_clks = {
	.hws	= {
		[CLK_CPUX]		= &cpux_clk.common.hw,
		[CLK_APB1]		= &apb1_clk.common.hw,
		[CLK_MBUS_DMA]		= &mbus_dma_clk.common.hw,
		[CLK_BUS_DMA]		= &bus_dma_clk.common.hw,
		[CLK_MMC1]		= &mmc1_clk.common.hw,
		[CLK_BUS_MMC1]		= &bus_mmc1_clk.common.hw,
		[CLK_BUS_UART0]		= &bus_uart0_clk.common.hw,
		[CLK_BUS_UART3]		= &bus_uart3_clk.common.hw,
		[CLK_BUS_I2C2]		= &bus_i2c2_clk.common.hw,
		[CLK_SPI0]		= &spi0_clk.common.hw,
		[CLK_BUS_SPI0]		= &bus_spi0_clk.common.hw,
		[CLK_USB_OHCI0]		= &usb_ohci0_clk.common.hw,
		[CLK_USB_PHY0]		= &usb_phy0_clk.common.hw,
		[CLK_BUS_OHCI0]		= &bus_ohci0_clk.common.hw,
		[CLK_BUS_EHCI0]		= &bus_ehci0_clk.common.hw,
		[CLK_BUS_OTG]		= &bus_otg_clk.common.hw,
		[CLK_OSC12M]		= &osc12M_clk.hw,
		[CLK_PLL_CPUX]		= &pll_cpux_clk.common.hw,
		[CLK_PLL_PERIPH0]	= &pll_periph0_clk.common.hw,
		[CLK_PLL_PERIPH0_2X]	= &pll_periph0_2x_clk.hw,
		[CLK_PSI_AHB1_AHB2]	= &psi_ahb1_ahb2_clk.common.hw,
		[CLK_AHB3]		= &ahb3_clk.common.hw,
		[CLK_APB2]		= &apb2_clk.common.hw,
	},
	.num	= CLK_NUMBER,
};

static const struct ccu_reset_map sun8i_v831_ccu_resets[] = {
	[RST_BUS_DMA]		= { 0x70c, BIT(16) },
	[RST_BUS_MMC1]		= { 0x84c, BIT(17) },
	[RST_BUS_UART0]		= { 0x90c, BIT(16) },
	[RST_BUS_UART3]		= { 0x90c, BIT(19) },
	[RST_BUS_I2C2]		= { 0x91c, BIT(18) },
	[RST_BUS_SPI0]		= { 0x96c, BIT(16) },
	[RST_USB_PHY0]		= { USB0_CLK_REG, BIT(30) },
	[RST_BUS_OHCI0]		= { 0xa8c, BIT(16) },
	[RST_BUS_EHCI0]		= { 0xa8c, BIT(20) },
	[RST_BUS_OTG]		= { 0xa8c, BIT(24) },
};

static const struct sunxi_ccu_desc sun8i_v831_ccu_desc = {
	.ccu_clks	= sun8i_v831_ccu_clks,
	.num_ccu_clks	= ARRAY_SIZE(sun8i_v831_ccu_clks),

	.hw_clks	= &sun8i_v831_hw_clks,

	.resets		= sun8i_v831_ccu_resets,
	.num_resets	= ARRAY_SIZE(sun8i_v831_ccu_resets),
};

static struct ccu_pll_nb sun8i_v831_pll_cpu_nb = {
	.common		= &pll_cpux_clk.common,
	.enable		= BIT(29),
	.lock		= BIT(28),
};

static struct ccu_mux_nb sun8i_v831_cpu_nb = {
	.common		= &cpux_clk.common,
	.cm		= &cpux_clk.mux,
	.delay_us	= 1,
	.bypass_index	= 4,
};

static int sun8i_v831_ccu_probe(struct platform_device *pdev)
{
	static const u32 pll_regs[] = { PLL_CPUX_REG, PLL_PERIPH0_REG };
	void __iomem *reg;
	int ret, i;
	u32 val;

	reg = devm_platform_ioremap_resource(pdev, 0);
	if (IS_ERR(reg))
		return PTR_ERR(reg);

	/* Without the lock enable bit, a PLL never reports that it has locked */
	for (i = 0; i < ARRAY_SIZE(pll_regs); i++) {
		val = readl(reg + pll_regs[i]);
		writel(val | BIT(29) | BIT(27), reg + pll_regs[i]);
	}

	/* The driver has no output divider for this PLL, so it has to be 1 */
	val = readl(reg + PLL_CPUX_REG);
	writel(val & ~GENMASK(17, 16), reg + PLL_CPUX_REG);

	/* Take OHCI's 12 MHz from the 48 MHz clock, the datasheet's first choice */
	val = readl(reg + USB0_CLK_REG);
	writel(val & ~GENMASK(25, 24), reg + USB0_CLK_REG);

	ret = devm_sunxi_ccu_probe(&pdev->dev, reg, &sun8i_v831_ccu_desc);
	if (ret)
		return ret;

	/*
	 * The CPU runs from another PLL while its own changes speed. The lock
	 * comes first, so the CPU is only moved back once its PLL is steady.
	 */
	ret = ccu_pll_notifier_register(&sun8i_v831_pll_cpu_nb);
	if (ret)
		return ret;

	return ccu_mux_notifier_register(pll_cpux_clk.common.hw.clk,
					 &sun8i_v831_cpu_nb);
}

static const struct of_device_id sun8i_v831_ccu_ids[] = {
	{ .compatible = "allwinner,sun8i-v831-ccu" },
	{ }
};
MODULE_DEVICE_TABLE(of, sun8i_v831_ccu_ids);

static struct platform_driver sun8i_v831_ccu_driver = {
	.probe	= sun8i_v831_ccu_probe,
	.driver	= {
		.name			= "sun8i-v831-ccu",
		.suppress_bind_attrs	= true,
		.of_match_table		= sun8i_v831_ccu_ids,
	},
};
module_platform_driver(sun8i_v831_ccu_driver);

MODULE_IMPORT_NS("SUNXI_CCU");
MODULE_DESCRIPTION("Support for the Allwinner V831 CCU");
MODULE_LICENSE("GPL");
