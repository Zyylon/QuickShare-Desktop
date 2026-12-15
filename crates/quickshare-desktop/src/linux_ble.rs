use anyhow::{Context, Result};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tokio::sync::mpsc;
use tracing::{info, warn};
use zbus::zvariant::{ObjectPath, OwnedValue, Value};
use zbus::{Connection, interface};

const ADV_PATH: &str = "/org/quickshare/ble/adv0";
const ADV_FAST_INIT_PATH: &str = "/org/quickshare/ble/adv1";
const ADV_AIRDROP_PATH: &str = "/org/quickshare/ble/adv_airdrop";
const APPLE_COMPANY_ID: u16 = 0x004C;
const APP_PATH: &str = "/org/quickshare/ble/app";
const SERVICE_PATH: &str = "/org/quickshare/ble/app/service0";
const CHAR_PATH: &str = "/org/quickshare/ble/app/service0/char0";
const FE2C_UUID: &str = "0000fe2c-0000-1000-8000-00805f9b34fb";
const FEF3_UUID: &str = "0000fef3-0000-1000-8000-00805f9b34fb";
const FE2D_CHAR_UUID: &str = "0000fe2d-0000-1000-8000-00805f9b34fb";

/// D-Bus `org.bluez.LEAdvertisement1` object advertising Quick Share's `0xFEF3` or `0xFE2C` beacon.
struct QuickShareBleAdvertisement {
    adv_type: &'static str,
    uuid: &'static str,
    data: Vec<u8>,
}

#[interface(name = "org.bluez.LEAdvertisement1")]
impl QuickShareBleAdvertisement {
    #[zbus(property)]
    fn r#type(&self) -> &str {
        self.adv_type
    }

    #[zbus(property)]
    fn service_uuids(&self) -> Vec<String> {
        vec![]
    }

    #[zbus(property)]
    fn service_data(&self) -> HashMap<String, OwnedValue> {
        let mut map = HashMap::new();
        let val = Value::from(self.data.clone())
            .try_to_owned()
            .expect("Vec<u8> converts to OwnedValue");
        map.insert(self.uuid.to_string(), val);
        map
    }

    fn release(&self) {
        info!("BlueZ released Quick Share BLE advertisement");
    }
}

/// D-Bus `org.bluez.LEAdvertisement1` for Apple `0x004C` AirDrop BLE Wakeup (`mosey::BleWakeupManager`).
struct AirDropWakeupAdvertisement {
    payload: Vec<u8>,
}

#[interface(name = "org.bluez.LEAdvertisement1")]
impl AirDropWakeupAdvertisement {
    #[zbus(property)]
    fn r#type(&self) -> &str {
        "broadcast"
    }

    #[zbus(property)]
    fn manufacturer_data(&self) -> HashMap<u16, OwnedValue> {
        let mut map = HashMap::new();
        let val = Value::from(self.payload.clone())
            .try_to_owned()
            .expect("Vec<u8> converts to OwnedValue");
        map.insert(APPLE_COMPANY_ID, val);
        map
    }

    fn release(&self) {
        info!("BlueZ released AirDrop 0x004C BLE wakeup advertisement");
    }
}

/// BlueZ `org.bluez.GattService1` for Nearby/Quick Share `0xFE2C`.
struct QuickShareGattService;

#[interface(name = "org.bluez.GattService1")]
impl QuickShareGattService {
    #[zbus(property, name = "UUID")]
    fn uuid(&self) -> &str {
        FE2C_UUID
    }

    #[zbus(property)]
    fn primary(&self) -> bool {
        true
    }
}

/// BlueZ `org.bluez.GattCharacteristic1` for Nearby Connections BLE control/upgrade packets.
struct QuickShareGattChar {
    rx_tx: mpsc::UnboundedSender<Vec<u8>>,
    last_value: Arc<Mutex<Vec<u8>>>,
}

#[interface(name = "org.bluez.GattCharacteristic1")]
impl QuickShareGattChar {
    #[zbus(property, name = "UUID")]
    fn uuid(&self) -> &str {
        FE2D_CHAR_UUID
    }

    #[zbus(property)]
    fn service(&self) -> ObjectPath<'_> {
        ObjectPath::from_static_str_unchecked(SERVICE_PATH)
    }

    #[zbus(property)]
    fn flags(&self) -> Vec<String> {
        vec![
            "read".into(),
            "write".into(),
            "write-without-response".into(),
            "notify".into(),
        ]
    }

    fn read_value(&self, _options: HashMap<String, Value<'_>>) -> Vec<u8> {
        self.last_value.lock().unwrap().clone()
    }

    fn write_value(&self, value: Vec<u8>, _options: HashMap<String, Value<'_>>) {
        *self.last_value.lock().unwrap() = value.clone();
        let _ = self.rx_tx.send(value);
    }
}

/// BlueZ `org.freedesktop.DBus.ObjectManager` for the GATT application.
struct GattAppObjectManager;

#[interface(name = "org.freedesktop.DBus.ObjectManager")]
impl GattAppObjectManager {
    fn get_managed_objects(
        &self,
    ) -> HashMap<ObjectPath<'_>, HashMap<String, HashMap<String, OwnedValue>>> {
        let mut root = HashMap::new();

        let mut svc_props = HashMap::new();
        svc_props.insert(
            "UUID".to_string(),
            Value::from(FE2C_UUID).try_to_owned().unwrap(),
        );
        svc_props.insert("Primary".to_string(), Value::from(true).try_to_owned().unwrap());
        let mut svc_ifaces = HashMap::new();
        svc_ifaces.insert("org.bluez.GattService1".to_string(), svc_props);
        root.insert(ObjectPath::from_static_str_unchecked(SERVICE_PATH), svc_ifaces);

        let mut char_props = HashMap::new();
        char_props.insert(
            "UUID".to_string(),
            Value::from(FE2D_CHAR_UUID).try_to_owned().unwrap(),
        );
        char_props.insert(
            "Service".to_string(),
            Value::from(ObjectPath::from_static_str_unchecked(SERVICE_PATH))
                .try_to_owned()
                .unwrap(),
        );
        char_props.insert(
            "Flags".to_string(),
            Value::from(vec!["read", "write", "write-without-response", "notify"])
                .try_to_owned()
                .unwrap(),
        );
        let mut char_ifaces = HashMap::new();
        char_ifaces.insert("org.bluez.GattCharacteristic1".to_string(), char_props);
        root.insert(ObjectPath::from_static_str_unchecked(CHAR_PATH), char_ifaces);

        root
    }
}

/// Manages BlueZ BLE `0xFE2C` advertising and GATT service registration so nearby
/// Android/Pixel devices wake up, discover, and negotiate transport upgrades.
pub struct BleAdvertiser {
    conn: Connection,
    active: bool,
    gatt_registered: bool,
    _gatt_rx: mpsc::UnboundedReceiver<Vec<u8>>,
    gatt_tx: mpsc::UnboundedSender<Vec<u8>>,
}

impl BleAdvertiser {
    pub async fn new() -> Result<Self> {
        let conn = Connection::system()
            .await
            .context("failed to connect to system D-Bus for BlueZ BLE")?;
        let (gatt_tx, gatt_rx) = mpsc::unbounded_channel();
        Ok(Self {
            conn,
            active: false,
            gatt_registered: false,
            _gatt_rx: gatt_rx,
            gatt_tx,
        })
    }

    async fn ensure_gatt_registered(&mut self) -> Result<()> {
        if self.gatt_registered {
            return Ok(());
        }
        let app_path = ObjectPath::try_from(APP_PATH)?;
        let svc_path = ObjectPath::try_from(SERVICE_PATH)?;
        let char_path = ObjectPath::try_from(CHAR_PATH)?;

        let obj_srv = self.conn.object_server();
        let _ = obj_srv.at(&app_path, GattAppObjectManager).await;
        let _ = obj_srv.at(&svc_path, QuickShareGattService).await;
        let _ = obj_srv
            .at(
                &char_path,
                QuickShareGattChar {
                    rx_tx: self.gatt_tx.clone(),
                    last_value: Arc::new(Mutex::new(Vec::new())),
                },
            )
            .await;

        let gatt_mgr = zbus::Proxy::new(
            &self.conn,
            "org.bluez",
            "/org/bluez/hci0",
            "org.bluez.GattManager1",
        )
        .await?;
        let options: HashMap<&str, Value<'_>> = HashMap::new();
        gatt_mgr
            .call_method("RegisterApplication", &(app_path, options))
            .await
            .context("BlueZ GattManager1.RegisterApplication failed")?;
        self.gatt_registered = true;
        info!("Registered Quick Share BLE GATT 0xFE2C service via BlueZ");
        Ok(())
    }

    pub async fn set_advertising(&mut self, enabled: bool, endpoint_id: &str, device_name: &str) -> Result<()> {
        if enabled == self.active {
            return Ok(());
        }

        let adv_path = ObjectPath::try_from(ADV_PATH)?;
        let adv1_path = ObjectPath::try_from(ADV_FAST_INIT_PATH)?;
        let adv_airdrop_path = ObjectPath::try_from(ADV_AIRDROP_PATH)?;
        let proxy = zbus::Proxy::new(
            &self.conn,
            "org.bluez",
            "/org/bluez/hci0",
            "org.bluez.LEAdvertisingManager1",
        )
        .await?;

        if enabled {
            if let Err(err) = self.ensure_gatt_registered().await {
                warn!(?err, "GATT 0xFE2C registration failed; continuing with BLE beacon");
            }
            // NearbySharing BLE v2 Fast Advertisement on 0xFEF3 (25 bytes = 6 header + 17 EndpointInfo + 2 deviceToken)
            // Using "broadcast" mode omits the 3-byte Flags AD record so 4 + 25 = 29 <= 31 bytes.
            let mut ep_info = Vec::with_capacity(17);
            ep_info.push(0x36); // version=1, visible=1, device_type=Laptop(3)
            let name_bytes = device_name.as_bytes();
            let short_len = name_bytes.len().min(15);
            ep_info.push(short_len as u8);
            ep_info.extend_from_slice(&name_bytes[..short_len]);
            ep_info.resize(17, 0x00);

            let mut fef3_data = Vec::with_capacity(25);
            fef3_data.push(0x23); // version=2, socketVersion=2, isFast=true
            for i in 0..4 {
                fef3_data.push(*endpoint_id.as_bytes().get(i).unwrap_or(&b'0'));
            }
            fef3_data.push(ep_info.len() as u8);
            fef3_data.extend_from_slice(&ep_info);
            fef3_data.extend_from_slice(&[0x4C, 0x54]); // 2-byte deviceToken

            let adv = QuickShareBleAdvertisement {
                adv_type: "broadcast",
                uuid: FEF3_UUID,
                data: fef3_data,
            };
            let _ = self.conn.object_server().remove::<QuickShareBleAdvertisement, _>(&adv_path).await;
            self.conn.object_server().at(&adv_path, adv).await?;

            let options: HashMap<&str, Value<'_>> = HashMap::new();
            proxy
                .call_method("RegisterAdvertisement", &(adv_path, options.clone()))
                .await
                .context("BlueZ RegisterAdvertisement (0xFEF3) failed")?;

            // Also register 0xFE2C Fast Initiation beacon on adv1
            let adv1 = QuickShareBleAdvertisement {
                adv_type: "peripheral",
                uuid: FE2C_UUID,
                data: vec![0xFC, 0x12, 0x8E],
            };
            let _ = self.conn.object_server().remove::<QuickShareBleAdvertisement, _>(&adv1_path).await;
            let _ = self.conn.object_server().at(&adv1_path, adv1).await;
            let _ = proxy
                .call_method("RegisterAdvertisement", &(adv1_path, options.clone()))
                .await;

            // Register Apple 0x004C AirDrop BLE Wakeup beacon (Continuity type 0x05, len 0x12)
            let airdrop_wakeup = AirDropWakeupAdvertisement {
                payload: vec![
                    0x05, 0x12, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00,
                    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
                ],
            };
            let _ = self
                .conn
                .object_server()
                .remove::<AirDropWakeupAdvertisement, _>(&adv_airdrop_path)
                .await;
            let _ = self
                .conn
                .object_server()
                .at(&adv_airdrop_path, airdrop_wakeup)
                .await;
            let _ = proxy
                .call_method("RegisterAdvertisement", &(adv_airdrop_path, options))
                .await;

            self.active = true;
            // Make Bluetooth Classic adapter discoverable while visible so Android Nearby
            // can discover this device even without a shared Wi-Fi subnet.
            if let Ok(adapter) = zbus::Proxy::new(
                &self.conn,
                "org.bluez",
                "/org/bluez/hci0",
                "org.bluez.Adapter1",
            )
            .await
            {
                let _ = adapter.set_property("DiscoverableTimeout", 0u32).await;
                let _ = adapter.set_property("Discoverable", true).await;
            }
            info!("Advertising Quick Share BLE 0xFEF3 + 0xFE2C beacons via BlueZ");
        } else {
            if let Err(err) = proxy
                .call_method("UnregisterAdvertisement", &(adv_path,))
                .await
            {
                warn!(?err, "BlueZ UnregisterAdvertisement failed");
            }
            let _ = proxy
                .call_method("UnregisterAdvertisement", &(adv1_path,))
                .await;
            let _ = proxy
                .call_method("UnregisterAdvertisement", &(adv_airdrop_path,))
                .await;
            self.active = false;
            info!("Stopped Quick Share BLE beacons");
        }

        Ok(())
    }
}

#[repr(C)]
struct SockAddrL2 {
    l2_family: u16,
    l2_psm: u16,
    l2_bdaddr: [u8; 6],
    l2_cid: u16,
    l2_bdaddr_type: u8,
}

/// Starts a BlueZ BLE L2CAP CoC (`BTPROTO_L2CAP`) server socket (`libbetocore::ble::start_l2cap_server`)
/// and returns the dynamically assigned LE PSM.
pub fn start_l2cap_coc_server() -> Result<(u16, std::os::fd::OwnedFd)> {
    use std::os::fd::FromRawFd;
    const AF_BLUETOOTH: i32 = 31;
    const BTPROTO_L2CAP: i32 = 0;
    const BDADDR_LE_PUBLIC: u8 = 1;

    unsafe {
        let fd = libc::socket(AF_BLUETOOTH, libc::SOCK_SEQPACKET | libc::SOCK_NONBLOCK, BTPROTO_L2CAP);
        if fd < 0 {
            anyhow::bail!("L2CAP socket() failed: {}", std::io::Error::last_os_error());
        }
        let owned = std::os::fd::OwnedFd::from_raw_fd(fd);
        let mut addr = SockAddrL2 {
            l2_family: AF_BLUETOOTH as u16,
            l2_psm: 0, // kernel assigns dynamic LE CoC PSM
            l2_bdaddr: [0; 6],
            l2_cid: 0,
            l2_bdaddr_type: BDADDR_LE_PUBLIC,
        };
        let rc = libc::bind(
            fd,
            (&raw const addr).cast::<libc::sockaddr>(),
            std::mem::size_of::<SockAddrL2>() as libc::socklen_t,
        );
        if rc < 0 {
            anyhow::bail!("L2CAP bind() failed: {}", std::io::Error::last_os_error());
        }
        if libc::listen(fd, 4) < 0 {
            anyhow::bail!("L2CAP listen() failed: {}", std::io::Error::last_os_error());
        }
        let mut len = std::mem::size_of::<SockAddrL2>() as libc::socklen_t;
        if libc::getsockname(fd, (&raw mut addr).cast::<libc::sockaddr>(), &raw mut len) < 0 {
            anyhow::bail!("L2CAP getsockname() failed: {}", std::io::Error::last_os_error());
        }
        let psm = u16::from_le(addr.l2_psm);
        info!(psm, "Started BlueZ BLE L2CAP CoC server");
        Ok((psm, owned))
    }
}
