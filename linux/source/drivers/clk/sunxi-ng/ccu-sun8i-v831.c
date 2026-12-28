// SPDX-License-Identifier: GPL-2.0
/*
 * Allwinner V831 clock driver, for the clocks and resets that an Ottocast
 * U2-Air uses. The registers are from chapter 3.3.5 of the V833/V831 datasheet
 * 1.0.
 *
 * I2C bus 3 is left out on purpose, its gate and its reset too: the U2-Air has
 * a copy-protection chip on it, and nothing may talk to that chip.
 *
 * Copyright (c) 2026 FrogAi
 */

#include <linux/clk-provider.h>
#include <linux/io.h>
#include <linux/platform_device.h>

#include <dt-bindings/clock/sun8i-v831-ccu.h>
#include <dt-bindings/reset/sun8i-v831-ccu.h>

#include "ccu_common.h"
#include "ccu_gate.h"
#include "ccu_mp.h"
#include "ccu_mult.h"
#include "ccu_mux.h"
#include "ccu_nkmp.h"
#include "ccu_reset.h"

#define PLL_CPUX_REG		0x000
#define PLL_PERIPH0_REG		0x020
#define USB0_CLK_REG		0xa70

/* Without the first a PLL never says that it's steady. The second lets it out */
#define PLL_LOCK_ENABLE		BIT(29)
#define PLL_OUTPUT_ENABLE	BIT(27)

/* The clocks that only this driver names, behind those the description does */
enum {
	CLK_PLL_CPUX = CLK_BUS_OTG + 1,
	CLK_PLL_PERIPH0_2X,
	CLK_PLL_PERIPH0,
	CLK_PSI_AHB1_AHB2,
	CLK_AHB3,
	CLK_APB2,
	CLK_NUMBER
};

static const struct clk_parent_data osc24M[] = {
	{ .fw_name = "hosc" }
};

/* The datasheet takes a factor of 12 or more */
static struct ccu_mult pll_cpux_clk = {
	.enable		= BIT(31),
	.lock		= BIT(28),
	.mult		= _SUNXI_CCU_MULT_MIN(8, 8, 12),
	.common		= {
		.reg		= PLL_CPUX_REG,
		.hw.init	= CLK_HW_INIT_PARENTS_DATA("pll-cpux", osc24M,
							   &ccu_mult_ops,
							   CLK_SET_RATE_UNGATE),
	},
};

/* 24 MHz * N / M / P, which is NKMP without a K */
static struct ccu_nkmp pll_periph0_2x_clk = {
	.enable		= BIT(31),
	.lock		= BIT(28),
	.n		= _SUNXI_CCU_MULT(8, 8),
	.m		= _SUNXI_CCU_DIV(1, 1),
	.p		= _SUNXI_CCU_DIV(0, 1),
	.common		= {
		.reg		= PLL_PERIPH0_REG,
		.hw.init	= CLK_HW_INIT_PARENTS_DATA("pll-periph0-2x", osc24M,
							   &ccu_nkmp_ops, 0),
	},
};

static const struct clk_hw *pll_periph0_2x_hws[] = {
	&pll_periph0_2x_clk.common.hw
};
static CLK_FIXED_FACTOR_HWS(pll_periph0_clk, "pll-periph0",
			    pll_periph0_2x_hws, 2, 1, 0);

static const struct clk_parent_data cpux_parents[] = {
	{ .fw_name = "hosc" },
	{ .fw_name = "losc" },
	{ .fw_name = "iosc" },
	{ .hw = &pll_cpux_clk.common.hw },
	{ .hw = &pll_periph0_clk.hw },
};
static SUNXI_CCU_MUX_DATA(cpux_clk, "cpux", cpux_parents, 0x500,
			  24, 3, CLK_SET_RATE_PARENT | CLK_IS_CRITICAL);

static const struct clk_parent_data psi_parents[] = {
	{ .fw_name = "hosc" },
	{ .fw_name = "losc" },
	{ .fw_name = "iosc" },
	{ .hw = &pll_periph0_clk.hw },
};
static SUNXI_CCU_MP_DATA_WITH_MUX(psi_ahb1_ahb2_clk, "psi-ahb1-ahb2",
				  psi_parents, 0x510,
				  0, 2,		/* M */
				  8, 2,		/* P */
				  24, 2,	/* mux */
				  CLK_IS_CRITICAL);

static const struct clk_parent_data ahb3_apb1_apb2_parents[] = {
	{ .fw_name = "hosc" },
	{ .fw_name = "losc" },
	{ .hw = &psi_ahb1_ahb2_clk.common.hw },
	{ .hw = &pll_periph0_clk.hw },
};
static SUNXI_CCU_MP_DATA_WITH_MUX(ahb3_clk, "ahb3",
				  ahb3_apb1_apb2_parents, 0x51c,
				  0, 2,		/* M */
				  8, 2,		/* P */
				  24, 2,	/* mux */
				  0);
static SUNXI_CCU_MP_DATA_WITH_MUX(apb1_clk, "apb1",
				  ahb3_apb1_apb2_parents, 0x520,
				  0, 2,		/* M */
				  8, 2,		/* P */
				  24, 2,	/* mux */
				  0);
static SUNXI_CCU_MP_DATA_WITH_MUX(apb2_clk, "apb2",
				  ahb3_apb1_apb2_parents, 0x524,
				  0, 2,		/* M */
				  8, 2,		/* P */
				  24, 2,	/* mux */
				  0);

static const struct clk_hw *psi_ahb1_ahb2_hws[] = {
	&psi_ahb1_ahb2_clk.common.hw
};
static const struct clk_hw *ahb3_hws[] = { &ahb3_clk.common.hw };
static const struct clk_hw *apb1_hws[] = { &apb1_clk.common.hw };
static const struct clk_hw *apb2_hws[] = { &apb2_clk.common.hw };

static SUNXI_CCU_GATE_HWS(bus_dma_clk, "bus-dma", psi_ahb1_ahb2_hws,
			  0x70c, BIT(0), 0);

/* It comes from the memory's clock, which Linux leaves alone and doesn't know */
static struct ccu_gate mbus_dma_clk = {
	.enable		= BIT(0),
	.common		= {
		.reg		= 0x804,
		.hw.init	= CLK_HW_INIT_NO_PARENT("mbus-dma",
							&ccu_gate_ops, 0),
	},
};

/*
 * Only the sources that a U2-Air uses. The chip also has PLL_UNI for this slot
 * and for the flash, and the doubled PERI0 for the flash.
 *
 * The clock is halved once more behind the register. The datasheet doesn't say
 * so, but it's that way in the A64, and Ottocast's own Linux sets about 100 MHz
 * here for a card clock of 50 MHz.
 */
static const struct clk_parent_data mmc1_parents[] = {
	{ .fw_name = "hosc" },
	{ .hw = &pll_periph0_2x_clk.common.hw },
};
static SUNXI_CCU_MP_DATA_WITH_MUX_GATE_POSTDIV(mmc1_clk, "mmc1",
					       mmc1_parents, 0x834,
					       0, 4,	/* M */
					       8, 2,	/* P */
					       24, 2,	/* mux */
					       BIT(31),	/* gate */
					       2,	/* post-div */
					       0);
static SUNXI_CCU_GATE_HWS(bus_mmc1_clk, "bus-mmc1", ahb3_hws,
			  0x84c, BIT(1), 0);

static SUNXI_CCU_GATE_HWS(bus_uart0_clk, "bus-uart0", apb2_hws,
			  0x90c, BIT(0), 0);
static SUNXI_CCU_GATE_HWS(bus_uart3_clk, "bus-uart3", apb2_hws,
			  0x90c, BIT(3), 0);

static SUNXI_CCU_GATE_HWS(bus_i2c2_clk, "bus-i2c2", apb2_hws,
			  0x91c, BIT(2), 0);

static const struct clk_parent_data spi0_parents[] = {
	{ .fw_name = "hosc" },
	{ .hw = &pll_periph0_clk.hw },
};
static SUNXI_CCU_MP_DATA_WITH_MUX_GATE(spi0_clk, "spi0", spi0_parents, 0x940,
				       0, 4,	/* M */
				       8, 2,	/* P */
				       24, 3,	/* mux */
				       BIT(31),	/* gate */
				       0);
static SUNXI_CCU_GATE_HWS(bus_spi0_clk, "bus-spi0", ahb3_hws,
			  0x96c, BIT(0), 0);

static SUNXI_CCU_GATE_HWS(bus_ths_clk, "bus-ths", apb1_hws,
			  0x9fc, BIT(0), 0);

/* 12 MHz, half of the 24 */
static SUNXI_CCU_GATE_DATA_WITH_PREDIV(usb_ohci0_clk, "usb-ohci0", osc24M,
				       USB0_CLK_REG, BIT(31), 2, 0);
static SUNXI_CCU_GATE_DATA(usb_phy0_clk, "usb-phy0", osc24M,
			   USB0_CLK_REG, BIT(29), 0);
static SUNXI_CCU_GATE_HWS(bus_ohci0_clk, "bus-ohci0", ahb3_hws,
			  0xa8c, BIT(0), 0);
static SUNXI_CCU_GATE_HWS(bus_ehci0_clk, "bus-ehci0", ahb3_hws,
			  0xa8c, BIT(4), 0);
static SUNXI_CCU_GATE_HWS(bus_otg_clk, "bus-otg", ahb3_hws,
			  0xa8c, BIT(8), 0);

static struct ccu_common *sun8i_v831_ccu_clks[] = {
	&pll_cpux_clk.common,
	&pll_periph0_2x_clk.common,
	&cpux_clk.common,
	&psi_ahb1_ahb2_clk.common,
	&ahb3_clk.common,
	&apb1_clk.common,
	&apb2_clk.common,
	&bus_dma_clk.common,
	&mbus_dma_clk.common,
	&mmc1_clk.common,
	&bus_mmc1_clk.common,
	&bus_uart0_clk.common,
	&bus_uart3_clk.common,
	&bus_i2c2_clk.common,
	&spi0_clk.common,
	&bus_spi0_clk.common,
	&bus_ths_clk.common,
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
		[CLK_BUS_DMA]		= &bus_dma_clk.common.hw,
		[CLK_MBUS_DMA]		= &mbus_dma_clk.common.hw,
		[CLK_MMC1]		= &mmc1_clk.common.hw,
		[CLK_BUS_MMC1]		= &bus_mmc1_clk.common.hw,
		[CLK_BUS_UART0]		= &bus_uart0_clk.common.hw,
		[CLK_BUS_UART3]		= &bus_uart3_clk.common.hw,
		[CLK_BUS_I2C2]		= &bus_i2c2_clk.common.hw,
		[CLK_SPI0]		= &spi0_clk.common.hw,
		[CLK_BUS_SPI0]		= &bus_spi0_clk.common.hw,
		[CLK_BUS_THS]		= &bus_ths_clk.common.hw,
		[CLK_USB_OHCI0]		= &usb_ohci0_clk.common.hw,
		[CLK_USB_PHY0]		= &usb_phy0_clk.common.hw,
		[CLK_BUS_OHCI0]		= &bus_ohci0_clk.common.hw,
		[CLK_BUS_EHCI0]		= &bus_ehci0_clk.common.hw,
		[CLK_BUS_OTG]		= &bus_otg_clk.common.hw,
		[CLK_PLL_CPUX]		= &pll_cpux_clk.common.hw,
		[CLK_PLL_PERIPH0_2X]	= &pll_periph0_2x_clk.common.hw,
		[CLK_PLL_PERIPH0]	= &pll_periph0_clk.hw,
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
	[RST_BUS_THS]		= { 0x9fc, BIT(16) },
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

static int sun8i_v831_ccu_probe(struct platform_device *pdev)
{
	void __iomem *reg;
	u32 val;

	reg = devm_platform_ioremap_resource(pdev, 0);
	if (IS_ERR(reg))
		return PTR_ERR(reg);

	/*
	 * Its output divider is only for less than 288 MHz, and Linux doesn't
	 * know of it here
	 */
	val = readl(reg + PLL_CPUX_REG);
	val &= ~GENMASK(17, 16);
	val |= PLL_LOCK_ENABLE | PLL_OUTPUT_ENABLE;
	writel(val, reg + PLL_CPUX_REG);

	val = readl(reg + PLL_PERIPH0_REG);
	val |= PLL_LOCK_ENABLE | PLL_OUTPUT_ENABLE;
	writel(val, reg + PLL_PERIPH0_REG);

	/* The slow USB host's 12 MHz come from the first choice, 48 MHz */
	val = readl(reg + USB0_CLK_REG);
	val &= ~GENMASK(25, 24);
	writel(val, reg + USB0_CLK_REG);

	return devm_sunxi_ccu_probe(&pdev->dev, reg, &sun8i_v831_ccu_desc);
}

static const struct of_device_id sun8i_v831_ccu_ids[] = {
	{ .compatible = "allwinner,sun8i-v831-ccu" },
	{ }
};

static struct platform_driver sun8i_v831_ccu_driver = {
	.probe	= sun8i_v831_ccu_probe,
	.driver	= {
		.name		= "sun8i-v831-ccu",
		.of_match_table	= sun8i_v831_ccu_ids,
	},
};
builtin_platform_driver(sun8i_v831_ccu_driver);
