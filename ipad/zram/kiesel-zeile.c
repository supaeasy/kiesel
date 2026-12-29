// SPDX-License-Identifier: GPL-2.0
/*
 * Berichtigt den Grafiktreiber apple-sgx im laufenden Kernel: Er liest den Zeilenzähler des Displays am Anfang des
 * Registerblocks statt bei 0x54. Dort ändert sich nie etwas, also wartet er bei jedem Bildwechsel sein Zeitlimit ab
 * (17 ms und mehr, höchstens rund 50 Bilder je Sekunde). Neuere Fassungen von Cascadia haben den Fehler nicht mehr und
 * würden durch dieses Modul falsch. Es lädt deshalb nur in genau dem Kernel, zu dem es gehört (uname -v).
 */
#include <linux/delay.h>
#include <linux/io.h>
#include <linux/module.h>
#include <linux/platform_device.h>
#include <linux/utsname.h>
#include <drm/drm_device.h>
#include <drm/drm_file.h>
#include <drm/drm_modes.h>
#include <drm/drm_simple_kms_helper.h>
#include <drm/apple_sgx_drm.h>
#include "apple_sgx.h"

#define POS 0x54
#define KERNELBAU "#1 SMP Tue Dec 29 08:47:45 UTC 2026"

/* Anfang der gleichnamigen Struktur aus apple_sgx_kms.c */
struct kms_anfang {
	struct apple_sgx *sgx;
	struct drm_simple_display_pipe pipe;
	struct drm_connector connector;
	struct drm_display_mode mode;
	struct hrtimer vblank_timer;
	ktime_t vblank_period;
	void __iomem *clcd, *clcd_pos;
	dma_addr_t boot_pa, shown;
};

static struct kms_anfang *kms;

static int __init zeile_init(void)
{
	struct device *dev = bus_find_device_by_name(&platform_bus_type, NULL, "35100000.gpu");
	struct apple_sgx *sgx = dev ? dev_get_drvdata(dev) : NULL;
	struct kms_anfang *k = sgx ? (struct kms_anfang *)sgx->kms : NULL;
	u32 a, b;
	int ret = -ENODEV;

	if (strcmp(utsname()->version, KERNELBAU))
		goto out;
	if (!k || k->sgx != sgx || sgx->fb_w != 768 || sgx->fb_h != 1024 || !k->clcd || !k->clcd_pos ||
	    k->boot_pa != 0x9f6fc000 || ktime_to_us(k->vblank_period) / 100 != 166 || offset_in_page(k->clcd_pos))
		goto out;
	if (readl(k->clcd + 0x44) != k->shown || readl(k->clcd_pos) != 4)
		goto out;
	a = readl(k->clcd_pos + POS) >> 9;
	usleep_range(3000, 3500);
	b = readl(k->clcd_pos + POS) >> 9;
	if (a == b || a >= 1024 || b >= 1024)
		goto out;
	kms = k;
	WRITE_ONCE(k->clcd_pos, k->clcd_pos + POS);
	pr_info("kiesel-zeile: Zeilenzaehler berichtigt (%u, %u)\n", a, b);
	ret = 0;
out:
	if (ret)
		pr_info("kiesel-zeile: Aufbau unbekannt oder schon richtig, nichts geaendert\n");
	put_device(dev);
	return ret;
}

static void __exit zeile_exit(void)
{
	WRITE_ONCE(kms->clcd_pos, kms->clcd_pos - POS);
}

module_init(zeile_init);
module_exit(zeile_exit);
MODULE_DESCRIPTION("apple-sgx: Zeilenzaehler des Displays an der richtigen Stelle lesen");
MODULE_LICENSE("GPL");
