//! A dynamic WFP session belongs to Veyl, never to the child process.
//! The private sublayer's permits do not override other firewall policies.
use crate::{Result, journal, platform};
use std::path::Path;
use windows::{
    Win32::{
        Foundation::HANDLE,
        NetworkManagement::{
            IpHelper::{
                ConvertInterfaceAliasToLuid, GetIfEntry2, GetUnicastIpAddressEntry, MIB_IF_ROW2,
                MIB_UNICASTIPADDRESS_ROW,
            },
            Ndis::IfOperStatusUp,
            WindowsFilteringPlatform::*,
        },
        Networking::WinSock::{AF_INET, SOCKADDR_IN, SOCKADDR_INET},
        System::Rpc::RPC_C_AUTHN_WINNT,
    },
    core::{GUID, HSTRING, PWSTR, w},
};

pub const ADMIN: &str = "Для Kill Switch нужны права администратора";
const FAILED: &str =
    "Не удалось включить Kill Switch. Проверьте службу базовой фильтрации Windows.";
const LAYERS: [GUID; 2] = [
    FWPM_LAYER_ALE_AUTH_CONNECT_V4,
    FWPM_LAYER_ALE_AUTH_CONNECT_V6,
];

pub fn adapter() -> Option<u64> {
    let mut row = MIB_IF_ROW2::default();
    unsafe {
        ConvertInterfaceAliasToLuid(w!("Veyl"), &mut row.InterfaceLuid)
            .ok()
            .ok()?;
        GetIfEntry2(&mut row).ok().ok()?;
        if row.OperStatus != IfOperStatusUp {
            return None;
        }
        // Verify the gateway belongs to this LUID, not just an adapter name.
        let mut addr = SOCKADDR_IN {
            sin_family: AF_INET,
            ..Default::default()
        };
        addr.sin_addr.S_un.S_addr = u32::from_ne_bytes([10, 75, 0, 1]);
        let mut unicast = MIB_UNICASTIPADDRESS_ROW {
            Address: SOCKADDR_INET { Ipv4: addr },
            InterfaceLuid: row.InterfaceLuid,
            ..Default::default()
        };
        GetUnicastIpAddressEntry(&mut unicast).ok().ok()?;
        Some(row.InterfaceLuid.Value)
    }
}

pub struct Guard {
    engine: HANDLE,
    key: GUID,
}

// A WFP engine handle is process-wide. The Client mutex serializes ownership.
unsafe impl Send for Guard {}

impl Drop for Guard {
    fn drop(&mut self) {
        // Also aborts any uncommitted transaction, including partial setup.
        if unsafe { FwpmEngineClose0(self.engine) } != 0 {
            journal::record(
                "error",
                "Windows",
                "Не удалось снять Kill Switch. Закройте Veyl.",
            );
        }
    }
}

fn check(code: u32) -> Result<()> {
    if code == 0 {
        Ok(())
    } else {
        journal::record("error", "Windows", format!("WFP 0x{code:08X}"));
        Err(FAILED.into())
    }
}

fn display() -> FWPM_DISPLAY_DATA0 {
    FWPM_DISPLAY_DATA0 {
        name: PWSTR(w!("Veyl Kill Switch").0.cast_mut()),
        ..Default::default()
    }
}

fn condition(
    field: GUID,
    kind: FWP_DATA_TYPE,
    value: FWP_CONDITION_VALUE0_0,
) -> FWPM_FILTER_CONDITION0 {
    FWPM_FILTER_CONDITION0 {
        fieldKey: field,
        matchType: FWP_MATCH_EQUAL,
        conditionValue: FWP_CONDITION_VALUE0 {
            r#type: kind,
            Anonymous: value,
        },
    }
}

impl Guard {
    pub fn arm(dir: &Path) -> Result<Self> {
        let guard = Self::stage(dir)?;
        unsafe {
            check(FwpmTransactionCommit0(guard.engine))?;
        }
        Ok(guard)
    }

    fn stage(dir: &Path) -> Result<Self> {
        if !platform::admin() {
            return Err(ADMIN.into());
        }
        let mut engine = HANDLE::default();
        let session = FWPM_SESSION0 {
            flags: FWPM_SESSION_FLAG_DYNAMIC,
            displayData: display(),
            txnWaitTimeoutInMSec: 5000,
            ..Default::default()
        };
        unsafe {
            check(FwpmEngineOpen0(
                None,
                RPC_C_AUTHN_WINNT,
                None,
                Some(&session),
                &mut engine,
            ))?;
            let guard = Self {
                engine,
                key: GUID::from_u128(uuid::Uuid::new_v4().as_u128()),
            };
            let sub = FWPM_SUBLAYER0 {
                subLayerKey: guard.key,
                displayData: display(),
                weight: 0x8000,
                ..Default::default()
            };
            check(FwpmTransactionBegin0(engine, 0))?;
            check(FwpmSubLayerAdd0(engine, &sub, None))?;
            guard.rule(0, FWP_ACTION_BLOCK, &mut [])?;
            let mut local = condition(
                FWPM_CONDITION_FLAGS,
                FWP_UINT32,
                FWP_CONDITION_VALUE0_0 {
                    uint32: FWP_CONDITION_FLAG_IS_LOOPBACK,
                },
            );
            local.matchType = FWP_MATCH_FLAGS_ALL_SET;
            guard.rule(4, FWP_ACTION_PERMIT, &mut [local])?;
            // Block cleartext external DNS even from the verified core. The
            // adapter and loopback permits above this weight still carry DNS.
            guard.rule(
                2,
                FWP_ACTION_BLOCK,
                &mut [condition(
                    FWPM_CONDITION_IP_REMOTE_PORT,
                    FWP_UINT16,
                    FWP_CONDITION_VALUE0_0 { uint16: 53 },
                )],
            )?;
            let mut app = std::ptr::null_mut();
            check(FwpmGetAppIdFromFileName0(
                &HSTRING::from(dir.join("xray.exe").as_os_str()),
                &mut app,
            ))?;
            let result = guard.rule(
                1,
                FWP_ACTION_PERMIT,
                &mut [condition(
                    FWPM_CONDITION_ALE_APP_ID,
                    FWP_BYTE_BLOB_TYPE,
                    FWP_CONDITION_VALUE0_0 { byteBlob: app },
                )],
            );
            FwpmFreeMemory0((&raw mut app).cast());
            result?;
            Ok(guard)
        }
    }

    pub fn allow_tun(&mut self, mut luid: u64) -> Result<()> {
        // A failed second transaction must leave the deny policy intact.
        unsafe {
            check(FwpmTransactionBegin0(self.engine, 0))?;
            let result = self
                .tun_rule(&mut luid)
                .and_then(|_| check(FwpmTransactionCommit0(self.engine)));
            if result.is_err() {
                let _ = FwpmTransactionAbort0(self.engine);
            }
            result
        }
    }

    fn tun_rule(&self, luid: &mut u64) -> Result<()> {
        self.rule(
            3,
            FWP_ACTION_PERMIT,
            &mut [condition(
                FWPM_CONDITION_IP_LOCAL_INTERFACE,
                FWP_UINT64,
                FWP_CONDITION_VALUE0_0 { uint64: luid },
            )],
        )
    }

    fn rule(
        &self,
        weight: u8,
        action: FWP_ACTION_TYPE,
        conditions: &mut [FWPM_FILTER_CONDITION0],
    ) -> Result<()> {
        for layer in LAYERS {
            let filter = FWPM_FILTER0 {
                displayData: display(),
                layerKey: layer,
                subLayerKey: self.key,
                weight: FWP_VALUE0 {
                    r#type: FWP_UINT8,
                    Anonymous: FWP_VALUE0_0 { uint8: weight },
                },
                action: FWPM_ACTION0 {
                    r#type: action,
                    ..Default::default()
                },
                numFilterConditions: conditions.len() as u32,
                filterCondition: if conditions.is_empty() {
                    std::ptr::null_mut()
                } else {
                    conditions.as_mut_ptr()
                },
                ..Default::default()
            };
            unsafe {
                check(FwpmFilterAdd0(self.engine, &filter, None, None))?;
            }
        }
        Ok(())
    }
}

#[test]
#[ignore = "administrator only, transactional validation without activating filters"]
fn validate_wfp_transaction() {
    let dir = std::env::var_os("VEYL_XRAY_DIR").unwrap();
    // No commit path in this test. BFE checks each real filter on add.
    let guard = Guard::stage(Path::new(&dir)).unwrap();
    guard.tun_rule(&mut 1).unwrap();
    unsafe {
        check(FwpmTransactionAbort0(guard.engine)).unwrap();
    }
}

#[test]
fn refusal_without_admin() {
    if !platform::admin() {
        assert_eq!(Guard::arm(Path::new(".")).err().as_deref(), Some(ADMIN));
    }
}
