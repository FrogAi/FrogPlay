// SPDX-License-Identifier: GPL-2.0
/*
 * Allwinner V831 pin driver. The pins are from chapter 11.6 of the V833/V831
 * datasheet 1.0, up to the highest that the V831 has in each port. The V833 has
 * more. What each pin can do comes from the hardware description.
 *
 * Copyright (c) 2026 FrogAi
 */

#include <linux/of.h>
#include <linux/pinctrl/pinctrl.h>
#include <linux/platform_device.h>

#include "pinctrl-sunxi.h"

static const u8 v831_nr_bank_pins[SUNXI_PINCTRL_MAX_BANKS] =
/*	  PA  PB  PC  PD  PE  PF  PG  PH  PI */
	{  0,  0,  5, 22, 18,  7,  8, 15,  5 };

static const unsigned int v831_irq_bank_map[] = { 2, 3, 4, 5, 6, 7, 8 };

static const u8 v831_irq_bank_muxes[SUNXI_PINCTRL_MAX_BANKS] =
/*	  PA  PB  PC  PD  PE  PF  PG  PH  PI */
	{  0,  0,  6,  6,  6,  6,  6,  6,  6 };

static struct sunxi_pinctrl_desc v831_pinctrl_data = {
	.irq_banks = ARRAY_SIZE(v831_irq_bank_map),
	.irq_bank_map = v831_irq_bank_map,
};

static int v831_pinctrl_probe(struct platform_device *pdev)
{
	return sunxi_pinctrl_dt_table_init(pdev, v831_nr_bank_pins,
					   v831_irq_bank_muxes,
					   &v831_pinctrl_data, 0);
}

static const struct of_device_id v831_pinctrl_match[] = {
	{ .compatible = "allwinner,sun8i-v831-pinctrl", },
	{}
};

static struct platform_driver v831_pinctrl_driver = {
	.probe	= v831_pinctrl_probe,
	.driver	= {
		.name		= "sun8i-v831-pinctrl",
		.of_match_table	= v831_pinctrl_match,
	},
};
builtin_platform_driver(v831_pinctrl_driver);
