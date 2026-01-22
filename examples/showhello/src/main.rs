#![no_std]
#![no_main]
#![deny(warnings)]

#[macro_use]
extern crate log;

extern crate alloc;
extern crate opensbi_rt;

use core::ptr::NonNull;
use flat_device_tree::{node::FdtNode, standard_nodes::Compatible, Fdt};
use log::LevelFilter;
use virtio_drivers::{
    device::gpu::VirtIOGpu,
    transport::{
        mmio::{MmioTransport, VirtIOHeader},
        DeviceType, Transport,
    },
};
use virtio_impl::HalImpl;

mod virtio_impl;

// 8x16 像素的简单位图字体 (H, e, l, l, o)
// 每个字符 8 像素宽，16 像素高
const FONT_H: [u8; 16] = [
    0b10000010,
    0b10000010,
    0b10000010,
    0b10000010,
    0b10000010,
    0b11111110,
    0b10000010,
    0b10000010,
    0b10000010,
    0b10000010,
    0b10000010,
    0b10000010,
    0b00000000,
    0b00000000,
    0b00000000,
    0b00000000,
];

const FONT_E: [u8; 16] = [
    0b11111110,
    0b10000000,
    0b10000000,
    0b10000000,
    0b10000000,
    0b11111100,
    0b10000000,
    0b10000000,
    0b10000000,
    0b10000000,
    0b10000000,
    0b11111110,
    0b00000000,
    0b00000000,
    0b00000000,
    0b00000000,
];

const FONT_L: [u8; 16] = [
    0b10000000,
    0b10000000,
    0b10000000,
    0b10000000,
    0b10000000,
    0b10000000,
    0b10000000,
    0b10000000,
    0b10000000,
    0b10000000,
    0b10000000,
    0b11111110,
    0b00000000,
    0b00000000,
    0b00000000,
    0b00000000,
];

const FONT_O: [u8; 16] = [
    0b01111100,
    0b10000010,
    0b10000010,
    0b10000010,
    0b10000010,
    0b10000010,
    0b10000010,
    0b10000010,
    0b10000010,
    0b10000010,
    0b10000010,
    0b01111100,
    0b00000000,
    0b00000000,
    0b00000000,
    0b00000000,
];

#[no_mangle]
extern "C" fn main(_hartid: usize, device_tree_paddr: usize) {
    log::set_max_level(LevelFilter::Info);
    init_dt(device_tree_paddr);
    info!("test end");
}

fn init_dt(dtb: usize) {
    info!("device tree @ {:#x}", dtb);
    let fdt = unsafe { Fdt::from_ptr(dtb as *const u8).unwrap() };
    walk_dt(fdt);
}

fn walk_dt(fdt: Fdt) {
    for node in fdt.all_nodes() {
        if let Some(compatible) = node.compatible() {
            if compatible.all().any(|s| s == "virtio,mmio") {
                virtio_probe(node);
            }
        }
    }
}

fn virtio_probe(node: FdtNode) {
    if let Some(reg) = node.reg().next() {
        let paddr = reg.starting_address as usize;
        let size = reg.size.unwrap();
        let vaddr = paddr;
        info!("walk dt addr={:#x}, size={:#x}", paddr, size);
        info!(
            "Device tree node {}: {:?}",
            node.name,
            node.compatible().map(Compatible::first),
        );
        let header = NonNull::new(vaddr as *mut VirtIOHeader).unwrap();
        match unsafe { MmioTransport::new(header, size) } {
            Err(e) => warn!("Error creating VirtIO MMIO transport: {}", e),
            Ok(transport) => {
                info!(
                    "Detected virtio MMIO device with vendor id {:#X}, device type {:?}, version {:?}",
                    transport.vendor_id(),
                    transport.device_type(),
                    transport.version(),
                );
                virtio_device(transport);
            }
        }
    }
}

fn virtio_device(transport: impl Transport) {
    match transport.device_type() {
        DeviceType::GPU => virtio_gpu(transport),
        t => warn!("Unrecognized virtio device: {:?}", t),
    }
}

/// 在 framebuffer 上绘制一个字符
fn draw_char(fb: &mut [u8], width: usize, x: usize, y: usize, font: &[u8; 16], scale: usize) {
    // 前景色: 白色
    let fg_r: u8 = 255;
    let fg_g: u8 = 255;
    let fg_b: u8 = 255;
    
    for (row, &bits) in font.iter().enumerate() {
        for col in 0..8 {
            if (bits >> (7 - col)) & 1 == 1 {
                // 绘制放大的像素块
                for sy in 0..scale {
                    for sx in 0..scale {
                        let px = x + col * scale + sx;
                        let py = y + row * scale + sy;
                        let idx = (py * width + px) * 4;
                        fb[idx] = fg_b;     // B
                        fb[idx + 1] = fg_g; // G
                        fb[idx + 2] = fg_r; // R
                        fb[idx + 3] = 0xff; // A
                    }
                }
            }
        }
    }
}

fn virtio_gpu<T: Transport>(transport: T) {
    let mut gpu = VirtIOGpu::<HalImpl, T>::new(transport).expect("failed to create gpu driver");
    let (width, height) = gpu.resolution().expect("failed to get resolution");
    let width = width as usize;
    let height = height as usize;
    info!("GPU resolution is {}x{}", width, height);
    let fb = gpu.setup_framebuffer().expect("failed to get fb");
    
    // 填充深蓝色背景
    for y in 0..height {
        for x in 0..width {
            let idx = (y * width + x) * 4;
            fb[idx] = 80;      // B
            fb[idx + 1] = 40;  // G
            fb[idx + 2] = 20;  // R
            fb[idx + 3] = 0xff; // A
        }
    }
    
    // 绘制 "Hello" 字符，放大 8 倍
    let scale = 8;
    let char_width = 8 * scale;
    let char_height = 16 * scale;
    let spacing = 2 * scale; // 字符间距
    
    // 计算居中位置
    let total_width = 5 * char_width + 4 * spacing; // "Hello" 5个字符
    let start_x = (width - total_width) / 2;
    let start_y = (height - char_height) / 2;
    
    // 绘制 H
    draw_char(fb, width, start_x, start_y, &FONT_H, scale);
    // 绘制 e
    draw_char(fb, width, start_x + char_width + spacing, start_y, &FONT_E, scale);
    // 绘制 l
    draw_char(fb, width, start_x + 2 * (char_width + spacing), start_y, &FONT_L, scale);
    // 绘制 l
    draw_char(fb, width, start_x + 3 * (char_width + spacing), start_y, &FONT_L, scale);
    // 绘制 o
    draw_char(fb, width, start_x + 4 * (char_width + spacing), start_y, &FONT_O, scale);
    
    gpu.flush().expect("failed to flush");
    
    info!("virtio-gpu displaying 'Hello' for ~3 seconds...");
    
    // 延迟约3秒（简单忙等待）
    for _ in 0..30000 {
        for _ in 0..100000 {
            unsafe {
                core::arch::asm!("nop");
            }
        }
    }

    info!("virtio-gpu test finished");
}
