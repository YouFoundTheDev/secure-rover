use core::sync::atomic::{AtomicBool, Ordering};

use cyw43::aligned_bytes;
use cyw43::{JoinOptions, PowerManagementMode};
use cyw43_pio::{PioSpi, RM2_CLOCK_DIVIDER};
use embassy_executor::Spawner;
use embassy_net::{
    udp::{PacketMetadata, UdpSocket},
    Config, IpAddress, IpEndpoint, IpListenEndpoint, Ipv4Address, Ipv4Cidr, Stack,
    StackResources, StaticConfigV4,
};
use embassy_rp::{
    dma,
    gpio::{Level, Output},
    peripherals::{DMA_CH1, PIN_23, PIN_24, PIN_25, PIN_29, PIO1},
    pio::Pio,
    Peri,
};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel};
use embassy_time::{Duration, Timer};
use heapless::Vec;
use rover_core::{CONTROL_PACKET_LEN, TELEMETRY_PACKET_LEN};
use static_cell::StaticCell;

use crate::Irqs;

const AP_SSID: &str = "SecureRover-B";
const AP_PASSWORD: &str = "rover-2026";
const ROVER_CONTROL_PORT: u16 = 5010;
const STATION_TELEMETRY_PORT: u16 = 5011;
const RETRY_JOIN_MS: u64 = 1500;

static WIFI_READY: AtomicBool = AtomicBool::new(false);
static WIFI_ERROR: AtomicBool = AtomicBool::new(false);
static CONTROL_RX: Channel<CriticalSectionRawMutex, [u8; CONTROL_PACKET_LEN], 16> = Channel::new();
static TELEMETRY_TX: Channel<CriticalSectionRawMutex, [u8; TELEMETRY_PACKET_LEN], 8> =
    Channel::new();

type Cyw43Runner =
    cyw43::Runner<'static, cyw43::SpiBus<Output<'static>, PioSpi<'static, PIO1, 0>>>;

pub fn start(
    spawner: &Spawner,
    pio1: Peri<'static, PIO1>,
    pwr_pin: Peri<'static, PIN_23>,
    dio_pin: Peri<'static, PIN_24>,
    cs_pin: Peri<'static, PIN_25>,
    clk_pin: Peri<'static, PIN_29>,
    dma: Peri<'static, DMA_CH1>,
) {
    if let Ok(task) = wifi_main_task(*spawner, pio1, pwr_pin, dio_pin, cs_pin, clk_pin, dma) {
        spawner.spawn(task);
    } else {
        WIFI_ERROR.store(true, Ordering::Relaxed);
    }
}

pub fn is_ready() -> bool {
    WIFI_READY.load(Ordering::Relaxed)
}

pub fn has_error() -> bool {
    WIFI_ERROR.load(Ordering::Relaxed)
}

pub fn try_recv_control_packet() -> Option<[u8; CONTROL_PACKET_LEN]> {
    CONTROL_RX.try_receive().ok()
}

pub fn queue_telemetry_packet(packet: [u8; TELEMETRY_PACKET_LEN]) {
    let _ = TELEMETRY_TX.try_send(packet);
}

#[embassy_executor::task]
async fn wifi_main_task(
    spawner: Spawner,
    pio1: Peri<'static, PIO1>,
    pwr_pin: Peri<'static, PIN_23>,
    dio_pin: Peri<'static, PIN_24>,
    cs_pin: Peri<'static, PIN_25>,
    clk_pin: Peri<'static, PIN_29>,
    dma: Peri<'static, DMA_CH1>,
) {
    let firmware = aligned_bytes!("../../cyw43-firmware/43439A0.bin");
    let clm = aligned_bytes!("../../cyw43-firmware/43439A0_clm.bin");
    let nvram = aligned_bytes!("../../cyw43-firmware/nvram_rp2040.bin");

    let pwr = Output::new(pwr_pin, Level::Low);
    let mut pio = Pio::new(pio1, Irqs);
    let dma = dma::Channel::new(dma, Irqs);
    let spi = PioSpi::new(
        &mut pio.common,
        pio.sm0,
        RM2_CLOCK_DIVIDER,
        pio.irq0,
        Output::new(cs_pin, Level::High),
        dio_pin,
        clk_pin,
        dma,
    );

    static STATE: StaticCell<cyw43::State> = StaticCell::new();
    let state = STATE.init(cyw43::State::new());
    let (net_device, mut control, runner) = cyw43::new(state, pwr, spi, firmware, nvram).await;

    if let Ok(task) = cyw43_runner_task(runner) {
        spawner.spawn(task);
    } else {
        WIFI_ERROR.store(true, Ordering::Relaxed);
        return;
    }

    control.init(clm).await;
    control.set_power_management(PowerManagementMode::None).await;

    let config = Config::ipv4_static(StaticConfigV4 {
        address: Ipv4Cidr::new(Ipv4Address::new(192, 168, 4, 2), 24),
        gateway: None,
        dns_servers: Vec::new(),
    });

    static RESOURCES: StaticCell<StackResources<4>> = StaticCell::new();
    let (stack, net_runner) = embassy_net::new(
        net_device,
        config,
        RESOURCES.init(StackResources::new()),
        0x524f_5645_5255_4450,
    );

    if let Ok(task) = net_runner_task(net_runner) {
        spawner.spawn(task);
    } else {
        WIFI_ERROR.store(true, Ordering::Relaxed);
        return;
    }

    loop {
        WIFI_READY.store(false, Ordering::Relaxed);

        match control
            .join(AP_SSID, JoinOptions::new(AP_PASSWORD.as_bytes()))
            .await
        {
            Ok(()) => break,
            Err(_) => {
                WIFI_ERROR.store(true, Ordering::Relaxed);
                Timer::after(Duration::from_millis(RETRY_JOIN_MS)).await;
            }
        }
    }

    // Static IP config is known after a successful join. Avoid blocking here:
    // on CYW43 this config signal can lag even though the UDP path is usable.
    WIFI_ERROR.store(false, Ordering::Relaxed);
    WIFI_READY.store(true, Ordering::Relaxed);

    if let Ok(task) = udp_control_rx_task(stack) {
        spawner.spawn(task);
    } else {
        WIFI_ERROR.store(true, Ordering::Relaxed);
    }
    if let Ok(task) = udp_telemetry_tx_task(stack) {
        spawner.spawn(task);
    } else {
        WIFI_ERROR.store(true, Ordering::Relaxed);
    }

    loop {
        if !stack.is_link_up() {
            WIFI_READY.store(false, Ordering::Relaxed);
        }
        Timer::after(Duration::from_secs(1)).await;
    }
}

#[embassy_executor::task]
async fn cyw43_runner_task(runner: Cyw43Runner) -> ! {
    runner.run().await
}

#[embassy_executor::task]
async fn net_runner_task(mut runner: embassy_net::Runner<'static, cyw43::NetDriver<'static>>) -> ! {
    runner.run().await
}

#[embassy_executor::task]
async fn udp_control_rx_task(stack: Stack<'static>) -> ! {
    static RX_META: StaticCell<[PacketMetadata; 4]> = StaticCell::new();
    static TX_META: StaticCell<[PacketMetadata; 1]> = StaticCell::new();
    static RX_BUF: StaticCell<[u8; 256]> = StaticCell::new();
    static TX_BUF: StaticCell<[u8; 64]> = StaticCell::new();

    let mut socket = UdpSocket::new(
        stack,
        RX_META.init([PacketMetadata::EMPTY; 4]),
        RX_BUF.init([0; 256]),
        TX_META.init([PacketMetadata::EMPTY; 1]),
        TX_BUF.init([0; 64]),
    );

    let _ = socket.bind(IpListenEndpoint {
        addr: None,
        port: ROVER_CONTROL_PORT,
    });

    let mut buf = [0u8; 96];
    loop {
        match socket.recv_from(&mut buf).await {
            Ok((len, _)) if len == CONTROL_PACKET_LEN => {
                let mut packet = [0u8; CONTROL_PACKET_LEN];
                packet.copy_from_slice(&buf[..CONTROL_PACKET_LEN]);
                let _ = CONTROL_RX.try_send(packet);
            }
            Ok(_) => {}
            Err(_) => Timer::after(Duration::from_millis(40)).await,
        }
    }
}

#[embassy_executor::task]
async fn udp_telemetry_tx_task(stack: Stack<'static>) -> ! {
    static RX_META: StaticCell<[PacketMetadata; 1]> = StaticCell::new();
    static TX_META: StaticCell<[PacketMetadata; 4]> = StaticCell::new();
    static RX_BUF: StaticCell<[u8; 64]> = StaticCell::new();
    static TX_BUF: StaticCell<[u8; 256]> = StaticCell::new();

    let mut socket = UdpSocket::new(
        stack,
        RX_META.init([PacketMetadata::EMPTY; 1]),
        RX_BUF.init([0; 64]),
        TX_META.init([PacketMetadata::EMPTY; 4]),
        TX_BUF.init([0; 256]),
    );
    let _ = socket.bind(0);

    let station = IpEndpoint::new(IpAddress::v4(192, 168, 4, 1), STATION_TELEMETRY_PORT);

    loop {
        let packet = TELEMETRY_TX.receive().await;
        let _ = socket.send_to(&packet, station).await;
    }
}
