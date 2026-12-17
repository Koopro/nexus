//! A short list of MAC prefixes (OUIs) for vendors common on home and small-office networks.
//! It only has to be good enough to pick an icon and a hint; unknown prefixes stay unnamed.

const OUIS: &[(&str, &str)] = &[
    // Raspberry Pi
    ("B827EB", "Raspberry Pi"),
    ("DCA632", "Raspberry Pi"),
    ("E45F01", "Raspberry Pi"),
    ("D83ADD", "Raspberry Pi"),
    ("28CDC1", "Raspberry Pi"),
    ("2CCF67", "Raspberry Pi"),
    // NAS
    ("001132", "Synology"),
    ("9009D0", "Synology"),
    ("00089B", "QNAP"),
    ("245EBE", "QNAP"),
    // Routers, switches, access points
    ("00040E", "AVM"),
    ("246511", "AVM"),
    ("3810D5", "AVM"),
    ("3CA62F", "AVM"),
    ("444E6D", "AVM"),
    ("7CFF4D", "AVM"),
    ("989BCB", "AVM"),
    ("BC0543", "AVM"),
    ("C02506", "AVM"),
    ("E0286D", "AVM"),
    ("DC396F", "AVM"),
    ("2C91AB", "AVM"),
    ("5C4979", "AVM"),
    ("00156D", "Ubiquiti"),
    ("002722", "Ubiquiti"),
    ("0418D6", "Ubiquiti"),
    ("18E829", "Ubiquiti"),
    ("24A43C", "Ubiquiti"),
    ("245A4C", "Ubiquiti"),
    ("44D9E7", "Ubiquiti"),
    ("687251", "Ubiquiti"),
    ("68D79A", "Ubiquiti"),
    ("7483C2", "Ubiquiti"),
    ("74ACB9", "Ubiquiti"),
    ("788A20", "Ubiquiti"),
    ("802AA8", "Ubiquiti"),
    ("B4FBE4", "Ubiquiti"),
    ("DC9FDB", "Ubiquiti"),
    ("E063DA", "Ubiquiti"),
    ("F09FC2", "Ubiquiti"),
    ("FCECDA", "Ubiquiti"),
    ("4C5E0C", "MikroTik"),
    ("64D154", "MikroTik"),
    ("6C3B6B", "MikroTik"),
    ("B869F4", "MikroTik"),
    ("CC2DE0", "MikroTik"),
    ("D4CA6D", "MikroTik"),
    ("E48D8C", "MikroTik"),
    ("488F5A", "MikroTik"),
    ("2CC81B", "MikroTik"),
    ("744D28", "MikroTik"),
    ("DC2C6E", "MikroTik"),
    ("18FD74", "MikroTik"),
    ("50C7BF", "TP-Link"),
    ("98DAC4", "TP-Link"),
    ("EC086B", "TP-Link"),
    ("14CC20", "TP-Link"),
    ("C04A00", "TP-Link"),
    ("F4F26D", "TP-Link"),
    ("6032B1", "TP-Link"),
    ("B04E26", "TP-Link"),
    ("30B5C2", "TP-Link"),
    ("A42BB0", "TP-Link"),
    ("54AF97", "TP-Link"),
    ("3C846A", "TP-Link"),
    ("00146C", "Netgear"),
    ("001E2A", "Netgear"),
    ("204E7F", "Netgear"),
    ("28C68E", "Netgear"),
    ("30469A", "Netgear"),
    ("A040A0", "Netgear"),
    ("C40415", "Netgear"),
    ("E091F5", "Netgear"),
    ("9C3DCF", "Netgear"),
    ("4494FC", "Netgear"),
    ("00000C", "Cisco"),
    // Media and smart home
    ("000E58", "Sonos"),
    ("5CAAFD", "Sonos"),
    ("7828CA", "Sonos"),
    ("949F3E", "Sonos"),
    ("B8E937", "Sonos"),
    ("48A6B8", "Sonos"),
    ("347E5C", "Sonos"),
    ("542A1B", "Sonos"),
    ("F4F5D8", "Google"),
    ("546009", "Google"),
    ("1CF29A", "Google"),
    ("3C5AB4", "Google"),
    ("20DFB9", "Google"),
    ("48D6D5", "Google"),
    ("F88FCA", "Google"),
    ("D86C63", "Google"),
    ("74C246", "Amazon"),
    ("F0272D", "Amazon"),
    ("44650D", "Amazon"),
    ("6854FD", "Amazon"),
    ("FC65DE", "Amazon"),
    ("0C47C9", "Amazon"),
    ("40B4CD", "Amazon"),
    ("84D6D0", "Amazon"),
    ("A002DC", "Amazon"),
    ("00FC8B", "Amazon"),
    ("001788", "Philips Hue"),
    ("ECB5FA", "Philips Hue"),
    ("240AC4", "Espressif"),
    ("30AEA4", "Espressif"),
    ("84F3EB", "Espressif"),
    ("A4CF12", "Espressif"),
    ("CC50E3", "Espressif"),
    ("ECFABC", "Espressif"),
    ("246F28", "Espressif"),
    ("3C71BF", "Espressif"),
    ("8CAAB5", "Espressif"),
    ("98F4AB", "Espressif"),
    ("BCDDC2", "Espressif"),
    ("C82B96", "Espressif"),
    ("E8DB84", "Espressif"),
    ("483FDA", "Espressif"),
    ("600194", "Espressif"),
    ("84CCA8", "Espressif"),
    ("A020A6", "Espressif"),
    // Computers and phones
    ("F01898", "Apple"),
    ("3C22FB", "Apple"),
    ("A483E7", "Apple"),
    ("ACBC32", "Apple"),
    ("8C8590", "Apple"),
    ("F40F24", "Apple"),
    ("147DDA", "Apple"),
    ("BCD074", "Apple"),
    ("28CFE9", "Apple"),
    ("705681", "Apple"),
    ("001CB3", "Apple"),
    ("D0817A", "Apple"),
    ("8866A5", "Apple"),
    // Printers
    ("008077", "Brother"),
    ("30055C", "Brother"),
    ("001BA9", "Brother"),
    // Virtual machines
    ("525400", "QEMU/KVM"),
    ("BC2411", "Proxmox"),
    ("005056", "VMware"),
    ("000C29", "VMware"),
    ("080027", "VirtualBox"),
    ("00155D", "Hyper-V"),
];

/// Normalises "aa:bb:cc:dd:ee:ff" or "AA-BB-..." to "aa:bb:cc:dd:ee:ff".
pub fn normalize_mac(s: &str) -> Option<String> {
    let hex: String = s.chars().filter(|c| c.is_ascii_hexdigit()).collect();
    if hex.len() != 12 {
        return None;
    }
    let lower = hex.to_lowercase();
    if lower == "000000000000" || lower == "ffffffffffff" {
        return None;
    }
    Some((0..6).map(|i| &lower[i * 2..i * 2 + 2]).collect::<Vec<_>>().join(":"))
}

pub fn mac_from_bytes(b: &[u8]) -> Option<String> {
    (b.len() == 6).then(|| b.iter().map(|x| format!("{x:02x}")).collect::<Vec<_>>().join(":"))
}

pub fn vendor(mac: &str) -> Option<&'static str> {
    let prefix: String = mac
        .chars()
        .filter(|c| c.is_ascii_hexdigit())
        .take(6)
        .collect::<String>()
        .to_uppercase();
    OUIS.iter().find(|(p, _)| *p == prefix).map(|(_, v)| *v)
}

/// Phones and laptops use random, "locally administered" MACs on Wi-Fi for privacy.
pub fn is_randomized(mac: &str) -> bool {
    u8::from_str_radix(mac.get(0..2).unwrap_or("00"), 16).is_ok_and(|b| b & 0x02 != 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn looks_up_vendors() {
        assert_eq!(normalize_mac("DC-A6-32-01-02-03").as_deref(), Some("dc:a6:32:01:02:03"));
        assert_eq!(vendor("dc:a6:32:01:02:03"), Some("Raspberry Pi"));
        assert_eq!(vendor("12:34:56:00:00:00"), None);
        assert!(is_randomized("da:a1:19:00:00:01"));
        assert!(!is_randomized("dc:a6:32:01:02:03"));
        assert!(normalize_mac("00:00:00:00:00:00").is_none());
    }

    #[test]
    fn table_is_well_formed() {
        for (p, _) in OUIS {
            assert_eq!(p.len(), 6, "{p}");
            assert!(
                p.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_lowercase()),
                "{p}"
            );
        }
    }
}
