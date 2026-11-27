#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

use mdns_sd::{DaemonStatus, IfKind, ServiceDaemon, ServiceInfo, UnregisterStatus};
use std::{
    io::{self, Read},
    net::{IpAddr, Ipv4Addr},
    time::Duration,
};

const SERVICE_TYPE: &str = "_nemory-nms._tcp.local.";
const SHUTDOWN_WAIT: Duration = Duration::from_secs(2);

fn services(mut args: impl Iterator<Item = String>) -> Result<Vec<ServiceInfo>, String> {
    let address: Ipv4Addr = args.next().ok_or("LAN-Adresse fehlt.")?
        .parse().map_err(|_| "Ungültige LAN-Adresse.")?;
    if address.is_loopback() || address.is_unspecified() || address.is_multicast() || address.is_broadcast() {
        return Err("Es wird eine gebundene LAN-Adresse benötigt.".into());
    }

    let host_id = address.to_string().replace('.', "-");
    let hostname = format!("nemory-nms-{host_id}.local.");
    let mut endpoints = Vec::new();
    for arg in args {
        let (scheme, port) = arg.split_once(':').ok_or("Ungültiger mDNS-Endpunkt.")?;
        let port: u16 = port.parse().map_err(|_| "Ungültiger mDNS-Port.")?;
        if !matches!(scheme, "http" | "https") || port == 0 ||
            endpoints.iter().any(|(known, _)| *known == scheme)
        {
            return Err("Ungültiger oder doppelter mDNS-Endpunkt.".into());
        }
        endpoints.push((scheme.to_owned(), port));
    }
    if endpoints.is_empty() {
        return Err("Es gibt keine aktiven LAN-Endpunkte.".into());
    }

    endpoints.into_iter().map(|(scheme, port)| {
        let name = format!("Nemory {} {host_id}-{port}", scheme.to_uppercase());
        let txt = [("scheme", scheme.as_str()), ("path", "/v1")];
        let mut service = ServiceInfo::new(SERVICE_TYPE, &name, &hostname, IpAddr::V4(address), port, &txt[..])
            .map_err(|error| error.to_string())?;
        service.set_interfaces(vec![IfKind::Addr(IpAddr::V4(address))]);
        Ok(service)
    }).collect()
}

fn advertise(services: Vec<ServiceInfo>, mut parent_pipe: impl Read) -> Result<(), String> {
    let daemon = ServiceDaemon::new().map_err(|error| error.to_string())?;
    let mut announced = Vec::new();
    let registration = services.into_iter().try_for_each(|service| {
        let name = service.get_fullname().to_owned();
        daemon.register(service).map_err(|error| error.to_string())?;
        announced.push(name);
        Ok(())
    });

    // The gateway owns the write end. Windows closes it even if the gateway is
    // terminated, so the announcer can send DNS-SD goodbye packets on its own.
    let wait = registration.and_then(|()| {
        io::copy(&mut parent_pipe, &mut io::sink()).map(|_| ()).map_err(|error| error.to_string())
    });
    let mut unregister_error = None;
    for name in announced {
        match daemon.unregister(&name) {
            Ok(status) if matches!(status.recv_timeout(SHUTDOWN_WAIT), Ok(UnregisterStatus::OK)) => {}
            _ => unregister_error = Some("Ein mDNS-Dienst konnte nicht abgemeldet werden.".to_owned()),
        }
    }
    // mdns-sd schedules one goodbye retransmission after 120 ms.
    // Leave its sockets open long enough to send it before stopping the daemon.
    std::thread::sleep(Duration::from_millis(250));
    let shutdown = daemon.shutdown().map_err(|error| error.to_string())?;
    if !matches!(shutdown.recv_timeout(SHUTDOWN_WAIT), Ok(DaemonStatus::Shutdown)) {
        return Err("mDNS konnte nicht vollständig beendet werden.".into());
    }
    wait.and_then(|()| unregister_error.map_or(Ok(()), Err))
}

fn main() -> std::process::ExitCode {
    match services(std::env::args().skip(1)).and_then(|services| advertise(services, io::stdin().lock())) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("mDNS: {error}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entries(args: &[&str]) -> Result<Vec<ServiceInfo>, String> {
        services(args.iter().map(|arg| arg.to_string()))
    }

    #[test]
    fn advertises_two_distinct_endpoints_with_only_the_required_txt() {
        let services = entries(&["192.168.178.10", "http:18141", "https:18142"]).unwrap();
        assert_ne!(services[0].get_fullname(), services[1].get_fullname());
        for (service, scheme, port) in [(&services[0], "http", 18141), (&services[1], "https", 18142)] {
            assert_eq!(service.get_type(), SERVICE_TYPE);
            assert_eq!(service.get_port(), port);
            assert_eq!(service.get_property_val_str("scheme"), Some(scheme));
            assert_eq!(service.get_property_val_str("path"), Some("/v1"));
            assert_eq!(service.get_properties().iter().count(), 2);
            assert_eq!(service.get_addresses().len(), 1);
        }
    }

    #[test]
    fn rejects_local_only_and_malformed_endpoints() {
        for args in [
            &["127.0.0.1", "http:18141"][..],
            &["0.0.0.0", "http:18141"],
            &["192.168.178.10", "https:0"],
            &["192.168.178.10", "ftp:18142"],
            &["192.168.178.10", "http:18141", "http:18142"],
        ] {
            assert!(entries(args).is_err(), "{args:?}");
        }
    }
}
