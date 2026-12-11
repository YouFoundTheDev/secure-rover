use core::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use core::sync::atomic::{AtomicU16, AtomicU32};

use cyw43::aligned_bytes;
use cyw43::PowerManagementMode;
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
    peripherals::{DMA_CH0, PIN_23, PIN_24, PIN_25, PIN_29, PIO0},
    pio::Pio,
    Peri,
};
use embassy_sync::{blocking_mutex::raw::CriticalSectionRawMutex, channel::Channel};
use embassy_time::Timer;
use heapless::Vec;
use rover_core::{CONTROL_PACKET_LEN, TELEMETRY_PACKET_LEN};
use station_core::{
    DASHBOARD_COMMAND_MAX_LEN, DASHBOARD_COMMAND_PORT, STATION_REPORT_MAX_LEN,
};
use static_cell::StaticCell;

use crate::Irqs;

const AP_SSID: &str = "SecureRover-B";
const AP_PASSWORD: &str = "rover-2026";
const AP_CHANNEL: u8 = 6;
const ROVER_CONTROL_PORT: u16 = 5010;
const STATION_TELEMETRY_PORT: u16 = 5011;

static WIFI_READY: AtomicBool = AtomicBool::new(false);
static WIFI_ERROR: AtomicBool = AtomicBool::new(false);
static WIFI_STAGE: AtomicU8 = AtomicU8::new(0);
static CONTROL_TX: Channel<CriticalSectionRawMutex, [u8; CONTROL_PACKET_LEN], 8> = Channel::new();
static TELEMETRY_RX: Channel<CriticalSectionRawMutex, [u8; TELEMETRY_PACKET_LEN], 8> =
    Channel::new();
static DASHBOARD_RX: Channel<CriticalSectionRawMutex, heapless::Vec<u8, DASHBOARD_COMMAND_MAX_LEN>, 8> =
    Channel::new();
static DASHBOARD_TX: Channel<CriticalSectionRawMutex, heapless::Vec<u8, STATION_REPORT_MAX_LEN>, 8> =
    Channel::new();
static DASHBOARD_REMOTE_IP: AtomicU32 = AtomicU32::new(0);
static DASHBOARD_REMOTE_PORT: AtomicU16 = AtomicU16::new(0);

type Cyw43Runner =
    cyw43::Runner<'static, cyw43::SpiBus<Output<'static>, PioSpi<'static, PIO0, 0>>>;

pub fn start(
    spawner: &Spawner,
    pio0: Peri<'static, PIO0>,
    pwr_pin: Peri<'static, PIN_23>,
    dio_pin: Peri<'static, PIN_24>,
    cs_pin: Peri<'static, PIN_25>,
    clk_pin: Peri<'static, PIN_29>,
    dma: Peri<'static, DMA_CH0>,
) {
    WIFI_STAGE.store(1, Ordering::Relaxed);
    if let Ok(task) = wifi_main_task(*spawner, pio0, pwr_pin, dio_pin, cs_pin, clk_pin, dma) {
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

pub fn stage() -> u8 {
    WIFI_STAGE.load(Ordering::Relaxed)
}

pub fn queue_control_packet(packet: [u8; CONTROL_PACKET_LEN]) {
    let _ = CONTROL_TX.try_send(packet);
}

pub fn try_recv_telemetry_packet() -> Option<[u8; TELEMETRY_PACKET_LEN]> {
    TELEMETRY_RX.try_receive().ok()
}

pub fn try_recv_dashboard_command() -> Option<heapless::Vec<u8, DASHBOARD_COMMAND_MAX_LEN>> {
    DASHBOARD_RX.try_receive().ok()
}

pub fn queue_station_report(packet: heapless::Vec<u8, STATION_REPORT_MAX_LEN>) {
    let _ = DASHBOARD_TX.try_send(packet);
}

#[embassy_executor::task]
async fn wifi_main_task(
    spawner: Spawner,
    pio0: Peri<'static, PIO0>,
    pwr_pin: Peri<'static, PIN_23>,
    dio_pin: Peri<'static, PIN_24>,
    cs_pin: Peri<'static, PIN_25>,
    clk_pin: Peri<'static, PIN_29>,
    dma: Peri<'static, DMA_CH0>,
) {
    WIFI_STAGE.store(2, Ordering::Relaxed);
    let firmware = aligned_bytes!("../../cyw43-firmware/43439A0.bin");
    WIFI_STAGE.store(3, Ordering::Relaxed);
    let clm = aligned_bytes!("../../cyw43-firmware/43439A0_clm.bin");
    WIFI_STAGE.store(4, Ordering::Relaxed);
    let nvram = aligned_bytes!("../../cyw43-firmware/nvram_rp2040.bin");

    let pwr = Output::new(pwr_pin, Level::Low);
    WIFI_STAGE.store(5, Ordering::Relaxed);
    let mut pio = Pio::new(pio0, Irqs);
    WIFI_STAGE.store(6, Ordering::Relaxed);
    WIFI_STAGE.store(7, Ordering::Relaxed);
    let dma = dma::Channel::new(dma, Irqs);
    WIFI_STAGE.store(8, Ordering::Relaxed);
    WIFI_STAGE.store(9, Ordering::Relaxed);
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
    WIFI_STAGE.store(10, Ordering::Relaxed);

    static STATE: StaticCell<cyw43::State> = StaticCell::new();
    WIFI_STAGE.store(11, Ordering::Relaxed);
    let state = STATE.init(cyw43::State::new());
    WIFI_STAGE.store(12, Ordering::Relaxed);
    WIFI_STAGE.store(13, Ordering::Relaxed);
    let (net_device, mut control, runner) = cyw43::new(state, pwr, spi, firmware, nvram).await;
    WIFI_STAGE.store(14, Ordering::Relaxed);

    WIFI_STAGE.store(15, Ordering::Relaxed);
    if let Ok(task) = cyw43_runner_task(runner) {
        spawner.spawn(task);
    } else {
        WIFI_ERROR.store(true, Ordering::Relaxed);
        return;
    }
    WIFI_STAGE.store(16, Ordering::Relaxed);

    WIFI_STAGE.store(17, Ordering::Relaxed);
    control.init(clm).await;
    WIFI_STAGE.store(18, Ordering::Relaxed);
    control.set_power_management(PowerManagementMode::None).await;

    WIFI_STAGE.store(19, Ordering::Relaxed);
    let config = Config::ipv4_static(StaticConfigV4 {
        address: Ipv4Cidr::new(Ipv4Address::new(192, 168, 4, 1), 24),
        gateway: None,
        dns_servers: Vec::new(),
    });

    static RESOURCES: StaticCell<StackResources<4>> = StaticCell::new();
    let (stack, net_runner) = embassy_net::new(
        net_device,
        config,
        RESOURCES.init(StackResources::new()),
        0x5354_4154_494f_4e31,
    );

    if let Ok(task) = net_runner_task(net_runner) {
        spawner.spawn(task);
    } else {
        WIFI_ERROR.store(true, Ordering::Relaxed);
        return;
    }
    WIFI_STAGE.store(20, Ordering::Relaxed);

    WIFI_STAGE.store(21, Ordering::Relaxed);
    control
        .start_ap_wpa2(AP_SSID, AP_PASSWORD, AP_CHANNEL)
        .await;
    WIFI_STAGE.store(22, Ordering::Relaxed);

    // Static IP config is already known. In CYW43 AP mode, waiting for the
    // stack's config/link flags can stall until a client associates, so keep
    // the AP usable and let telemetry tell us when the rover arrives.
    WIFI_READY.store(true, Ordering::Relaxed);
    WIFI_ERROR.store(false, Ordering::Relaxed);

    if let Ok(task) = udp_control_tx_task(stack) {
        spawner.spawn(task);
    } else {
        WIFI_ERROR.store(true, Ordering::Relaxed);
    }
    if let Ok(task) = udp_telemetry_rx_task(stack) {
        spawner.spawn(task);
    } else {
        WIFI_ERROR.store(true, Ordering::Relaxed);
    }
    if let Ok(task) = udp_dashboard_command_rx_task(stack) {
        spawner.spawn(task);
    } else {
        WIFI_ERROR.store(true, Ordering::Relaxed);
    }
    if let Ok(task) = udp_station_report_tx_task(stack) {
        spawner.spawn(task);
    } else {
        WIFI_ERROR.store(true, Ordering::Relaxed);
    }
    WIFI_STAGE.store(23, Ordering::Relaxed);

    loop {
        WIFI_READY.store(true, Ordering::Relaxed);
        Timer::after_secs(1).await;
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
async fn udp_control_tx_task(stack: Stack<'static>) -> ! {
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

    let rover = IpEndpoint::new(IpAddress::v4(192, 168, 4, 2), ROVER_CONTROL_PORT);

    loop {
        let packet = CONTROL_TX.receive().await;
        let _ = socket.send_to(&packet, rover).await;
    }
}

#[embassy_executor::task]
async fn udp_telemetry_rx_task(stack: Stack<'static>) -> ! {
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
        port: STATION_TELEMETRY_PORT,
    });

    let mut buf = [0u8; 96];
    loop {
        match socket.recv_from(&mut buf).await {
            Ok((len, _)) if len == TELEMETRY_PACKET_LEN => {
                let mut packet = [0u8; TELEMETRY_PACKET_LEN];
                packet.copy_from_slice(&buf[..TELEMETRY_PACKET_LEN]);
                let _ = TELEMETRY_RX.try_send(packet);
            }
            Ok(_) => {}
            Err(_) => Timer::after_millis(40).await,
        }
    }
}

#[embassy_executor::task]
async fn udp_dashboard_command_rx_task(stack: Stack<'static>) -> ! {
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
        port: DASHBOARD_COMMAND_PORT,
    });

    let mut buf = [0u8; DASHBOARD_COMMAND_MAX_LEN];
    loop {
        match socket.recv_from(&mut buf).await {
            Ok((len, endpoint)) if len <= DASHBOARD_COMMAND_MAX_LEN => {
                let IpAddress::Ipv4(addr) = endpoint.endpoint.addr;
                DASHBOARD_REMOTE_IP.store(u32::from_be_bytes(addr.octets()), Ordering::Relaxed);
                DASHBOARD_REMOTE_PORT.store(endpoint.endpoint.port, Ordering::Relaxed);

                let mut packet = heapless::Vec::<u8, DASHBOARD_COMMAND_MAX_LEN>::new();
                let _ = packet.extend_from_slice(&buf[..len]);
                let _ = DASHBOARD_RX.try_send(packet);
            }
            Ok(_) => {}
            Err(_) => Timer::after_millis(40).await,
        }
    }
}

#[embassy_executor::task]
async fn udp_station_report_tx_task(stack: Stack<'static>) -> ! {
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

    loop {
        let packet = DASHBOARD_TX.receive().await;
        let ip = DASHBOARD_REMOTE_IP.load(Ordering::Relaxed);
        let port = DASHBOARD_REMOTE_PORT.load(Ordering::Relaxed);
        if ip == 0 || port == 0 {
            continue;
        }

        let [a, b, c, d] = ip.to_be_bytes();
        let addr = Ipv4Address::new(a, b, c, d);
        let endpoint = IpEndpoint::new(IpAddress::Ipv4(addr), port);
        let _ = socket.send_to(&packet, endpoint).await;
    }
}
