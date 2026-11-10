use std::fs;
use std::path::{Path, PathBuf};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RingBuffer<T: Copy + Default, const N: usize = 60> {
    data: [T; N],
    len: usize,
    head: usize,
}

impl<T: Copy + Default, const N: usize> Default for RingBuffer<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: Copy + Default, const N: usize> RingBuffer<T, N> {
    pub fn new() -> Self {
        Self {
            data: [T::default(); N],
            len: 0,
            head: 0,
        }
    }

    pub fn clear(&mut self) {
        self.len = 0;
        self.head = 0;
        self.data.fill(T::default());
    }

    pub fn push(&mut self, val: T) {
        self.data[self.head] = val;
        self.head = (self.head + 1) % N;
        if self.len < N {
            self.len += 1;
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn latest(&self) -> Option<T> {
        if self.len == 0 {
            None
        } else {
            let last_idx = if self.head == 0 { N - 1 } else { self.head - 1 };
            Some(self.data[last_idx])
        }
    }

    pub fn to_vec(&self) -> Vec<T> {
        if self.len == 0 {
            return Vec::new();
        }
        let mut v = Vec::with_capacity(self.len);
        let start = if self.len < N { 0 } else { self.head };
        for i in 0..self.len {
            v.push(self.data[(start + i) % N]);
        }
        v
    }
}

impl<T: Copy + Default + PartialOrd, const N: usize> RingBuffer<T, N> {
    pub fn max_value(&self) -> Option<T> {
        if self.len == 0 {
            None
        } else {
            let mut m = self.data[0];
            for i in 1..self.len {
                let val = self.data[i];
                if val > m {
                    m = val;
                }
            }
            Some(m)
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct StatsSampleData {
    pub cpu_pct: f32,
    pub cpu_cores: Vec<f32>,
    pub ram_used_bytes: u64,
    pub ram_total_bytes: u64,
    pub ram_pct: f32,
    pub swap_used_bytes: u64,
    pub swap_total_bytes: u64,
    pub swap_available: bool,
    pub swap_pct: f32,
    pub disk_used_bytes: u64,
    pub disk_total_bytes: u64,
    pub disk_free_bytes: u64,
    pub disk_pct: f32,
    pub cpu_temp_c: Option<f32>,
    pub gpu_temp_c: Option<f32>,
    pub gpu_busy_pct: Option<f32>,
    pub gpu_available: bool,
    pub net_rx_bytes_sec: f32,
    pub net_tx_bytes_sec: f32,
    pub net_interface: String,
    pub net_is_wireless: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct WifiInfo {
    pub ssid: String,
    pub signal_pct: u8,
    pub is_connected: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct HwmonSensors {
    pub cpu_temp_path: Option<PathBuf>,
    pub gpu_temp_path: Option<PathBuf>,
    pub gpu_runtime_status_path: Option<PathBuf>,
    pub gpu_busy_path: Option<PathBuf>,
    pub has_nvidia: bool,
}

#[derive(Default)]
pub struct SamplerState {
    pub sensors: Option<HwmonSensors>,
    pub last_cpu: Option<(u64, u64)>,
    pub last_cores: Vec<(u64, u64)>,
    pub last_net_bytes: Option<(u64, u64, Instant)>,
    pub last_disk_sample: Option<(u64, u64, u64, f32, Instant)>,
    pub last_swap_sample: Option<(u64, u64, bool, f32, Instant)>,
    pub last_gpu_sample: Option<(Option<f32>, bool, Instant)>,
}

impl SamplerState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn reset_baselines(&mut self) {
        self.last_cpu = None;
        self.last_cores.clear();
        self.last_net_bytes = None;
        self.last_disk_sample = None;
        self.last_swap_sample = None;
        self.last_gpu_sample = None;
    }
}

pub fn discover_hwmon_sensors(hwmon_root: &Path) -> HwmonSensors {
    let mut sensors = HwmonSensors::default();

    if let Ok(entries) = fs::read_dir(hwmon_root) {
        for entry in entries.flatten() {
            let p = entry.path();
            if !p.is_dir() {
                continue;
            }
            let name = fs::read_to_string(p.join("name"))
                .unwrap_or_default()
                .trim()
                .to_lowercase();

            if name.contains("coretemp") || name.contains("k10temp") || name.contains("zenpower") {
                // Find package or highest temp
                let mut chosen: Option<PathBuf> = None;
                let mut highest_temp: i64 = -1;

                if let Ok(files) = fs::read_dir(&p) {
                    for f in files.flatten() {
                        let fname = f.file_name().to_string_lossy().to_string();
                        if fname.starts_with("temp") && fname.ends_with("_label") {
                            let label = fs::read_to_string(f.path()).unwrap_or_default().to_lowercase();
                            if label.contains("package id 0") || label.contains("tctl") || label.contains("tdie") {
                                let prefix = &fname[..fname.len() - "_label".len()];
                                let input_path = p.join(format!("{prefix}_input"));
                                if input_path.exists() {
                                    chosen = Some(input_path);
                                    break;
                                }
                            }
                        } else if fname.starts_with("temp") && fname.ends_with("_input") {
                            if let Ok(val_str) = fs::read_to_string(f.path()) {
                                if let Ok(val) = val_str.trim().parse::<i64>() {
                                    if val > highest_temp {
                                        highest_temp = val;
                                        if chosen.is_none() {
                                            chosen = Some(f.path());
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if sensors.cpu_temp_path.is_none() {
                    sensors.cpu_temp_path = chosen;
                }
            } else if name.contains("amdgpu") {
                if let Ok(files) = fs::read_dir(&p) {
                    for f in files.flatten() {
                        let fname = f.file_name().to_string_lossy().to_string();
                        if fname.starts_with("temp") && fname.ends_with("_input") {
                            sensors.gpu_temp_path = Some(f.path());
                            break;
                        }
                    }
                }
            }
        }
    }

    // Discover GPU busy & runtime status
    if let Ok(cards) = fs::read_dir("/sys/class/drm") {
        for card in cards.flatten() {
            let card_path = card.path();
            let name = card.file_name().to_string_lossy().to_string();
            if name.starts_with("card") && !name.contains('-') {
                let dev_path = card_path.join("device");
                let busy_path = dev_path.join("gpu_busy_percent");
                let status_path = dev_path.join("power/runtime_status");

                if busy_path.exists() {
                    sensors.gpu_busy_path = Some(busy_path);
                    if status_path.exists() {
                        sensors.gpu_runtime_status_path = Some(status_path);
                    }
                    break;
                }
            }
        }
    }

    // Check for nvidia-smi
    if sensors.gpu_busy_path.is_none() {
        if let Ok(out) = std::process::Command::new("which").arg("nvidia-smi").output() {
            if out.status.success() {
                sensors.has_nvidia = true;
            }
        }
    }

    sensors
}

pub fn sample_cpu(
    stat_content: &str,
    last_total: &mut Option<(u64, u64)>,
    last_cores: &mut Vec<(u64, u64)>,
) -> (f32, Vec<f32>) {
    let mut total_pct = 0.0f32;
    let mut per_core_pct = Vec::new();
    let mut core_idx = 0;

    for line in stat_content.lines() {
        if line.starts_with("cpu ") {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 5 {
                let user: u64 = parts[1].parse().unwrap_or(0);
                let nice: u64 = parts[2].parse().unwrap_or(0);
                let system: u64 = parts[3].parse().unwrap_or(0);
                let idle: u64 = parts[4].parse().unwrap_or(0);
                let iowait: u64 = parts.get(5).and_then(|s| s.parse().ok()).unwrap_or(0);
                let irq: u64 = parts.get(6).and_then(|s| s.parse().ok()).unwrap_or(0);
                let softirq: u64 = parts.get(7).and_then(|s| s.parse().ok()).unwrap_or(0);
                let steal: u64 = parts.get(8).and_then(|s| s.parse().ok()).unwrap_or(0);

                let total = user + nice + system + idle + iowait + irq + softirq + steal;
                let idle_all = idle + iowait;

                if let Some((prev_total, prev_idle)) = *last_total {
                    let diff_total = total.saturating_sub(prev_total);
                    let diff_idle = idle_all.saturating_sub(prev_idle);
                    if diff_total > 0 {
                        total_pct = ((diff_total.saturating_sub(diff_idle)) as f32 / diff_total as f32 * 100.0).clamp(0.0, 100.0);
                    }
                }
                *last_total = Some((total, idle_all));
            }
        } else if line.starts_with("cpu") && line.chars().nth(3).map(|c| c.is_ascii_digit()).unwrap_or(false) {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() >= 5 {
                let user: u64 = parts[1].parse().unwrap_or(0);
                let nice: u64 = parts[2].parse().unwrap_or(0);
                let system: u64 = parts[3].parse().unwrap_or(0);
                let idle: u64 = parts[4].parse().unwrap_or(0);
                let iowait: u64 = parts.get(5).and_then(|s| s.parse().ok()).unwrap_or(0);
                let irq: u64 = parts.get(6).and_then(|s| s.parse().ok()).unwrap_or(0);
                let softirq: u64 = parts.get(7).and_then(|s| s.parse().ok()).unwrap_or(0);
                let steal: u64 = parts.get(8).and_then(|s| s.parse().ok()).unwrap_or(0);

                let total = user + nice + system + idle + iowait + irq + softirq + steal;
                let idle_all = idle + iowait;

                let mut pct = 0.0f32;
                if core_idx < last_cores.len() {
                    let (prev_total, prev_idle) = last_cores[core_idx];
                    let diff_total = total.saturating_sub(prev_total);
                    let diff_idle = idle_all.saturating_sub(prev_idle);
                    if diff_total > 0 {
                        pct = ((diff_total.saturating_sub(diff_idle)) as f32 / diff_total as f32 * 100.0).clamp(0.0, 100.0);
                    }
                    last_cores[core_idx] = (total, idle_all);
                } else {
                    last_cores.push((total, idle_all));
                }
                per_core_pct.push(pct);
                core_idx += 1;
            }
        }
    }

    (total_pct, per_core_pct)
}

pub fn sample_memory(meminfo_content: &str) -> (u64, u64, f32, u64, u64, bool, f32) {
    let mut mem_total_kb = 0u64;
    let mut mem_avail_kb = 0u64;
    let mut swap_total_kb = 0u64;
    let mut swap_free_kb = 0u64;

    for line in meminfo_content.lines() {
        if line.starts_with("MemTotal:") {
            mem_total_kb = parse_meminfo_val(line);
        } else if line.starts_with("MemAvailable:") {
            mem_avail_kb = parse_meminfo_val(line);
        } else if line.starts_with("SwapTotal:") {
            swap_total_kb = parse_meminfo_val(line);
        } else if line.starts_with("SwapFree:") {
            swap_free_kb = parse_meminfo_val(line);
        }
    }

    let ram_total_bytes = mem_total_kb * 1024;
    let ram_used_bytes = mem_total_kb.saturating_sub(mem_avail_kb) * 1024;
    let ram_pct = if ram_total_bytes > 0 {
        (ram_used_bytes as f32 / ram_total_bytes as f32 * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };

    let swap_total_bytes = swap_total_kb * 1024;
    let swap_used_bytes = swap_total_kb.saturating_sub(swap_free_kb) * 1024;
    let swap_available = swap_total_bytes > 0;
    let swap_pct = if swap_available {
        (swap_used_bytes as f32 / swap_total_bytes as f32 * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };

    (ram_used_bytes, ram_total_bytes, ram_pct, swap_used_bytes, swap_total_bytes, swap_available, swap_pct)
}

fn parse_meminfo_val(line: &str) -> u64 {
    line.split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(0)
}

pub fn sample_disk(path: &str) -> (u64, u64, u64, f32) {
    use std::ffi::CString;
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    if let Ok(c_path) = CString::new(path) {
        let ret = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat) };
        if ret == 0 && stat.f_blocks > 0 {
            let frsize = stat.f_frsize as u64;
            let free_bytes = stat.f_bavail as u64 * frsize;
            let used_bytes = stat.f_blocks.saturating_sub(stat.f_bfree) as u64 * frsize;
            let total_bytes = used_bytes + free_bytes;
            let pct = if total_bytes > 0 {
                (used_bytes as f32 / total_bytes as f32 * 100.0).clamp(0.0, 100.0)
            } else {
                0.0
            };
            return (used_bytes, total_bytes, free_bytes, pct);
        }
    }
    (0, 0, 0, 0.0)
}

pub fn sample_temps(sensors: &HwmonSensors) -> (Option<f32>, Option<f32>) {
    let cpu_temp = sensors.cpu_temp_path.as_ref().and_then(|p| {
        fs::read_to_string(p).ok().and_then(|s| {
            s.trim().parse::<f32>().ok().map(|m| m / 1000.0)
        })
    });

    let gpu_temp = sensors.gpu_temp_path.as_ref().and_then(|p| {
        fs::read_to_string(p).ok().and_then(|s| {
            s.trim().parse::<f32>().ok().map(|m| m / 1000.0)
        })
    });

    (cpu_temp, gpu_temp)
}

pub fn sample_gpu(
    sensors: &HwmonSensors,
    last_gpu: &mut Option<(Option<f32>, bool, Instant)>,
    now: Instant,
) -> (Option<f32>, bool) {
    if let Some((prev_busy, prev_avail, prev_time)) = *last_gpu {
        if now.duration_since(prev_time).as_secs() < 3 {
            return (prev_busy, prev_avail);
        }
    }

    // Check runtime status first
    if let Some(ref st_path) = sensors.gpu_runtime_status_path {
        let status = fs::read_to_string(st_path).unwrap_or_default().trim().to_lowercase();
        if status != "active" {
            let res = (None, false);
            *last_gpu = Some((None, false, now));
            return res;
        }
    }

    // AMD gpu_busy_percent
    if let Some(ref b_path) = sensors.gpu_busy_path {
        if let Ok(val_str) = fs::read_to_string(b_path) {
            if let Ok(pct) = val_str.trim().parse::<f32>() {
                let res = (Some(pct.clamp(0.0, 100.0)), true);
                *last_gpu = Some((Some(pct.clamp(0.0, 100.0)), true, now));
                return res;
            }
        }
    }

    // Nvidia fallback
    if sensors.has_nvidia {
        if let Ok(out) = std::process::Command::new("nvidia-smi")
            .args(["--query-gpu=utilization.gpu", "--format=csv,noheader,nounits"])
            .output()
        {
            if out.status.success() {
                if let Ok(pct) = String::from_utf8_lossy(&out.stdout).trim().parse::<f32>() {
                    let res = (Some(pct.clamp(0.0, 100.0)), true);
                    *last_gpu = Some((Some(pct.clamp(0.0, 100.0)), true, now));
                    return res;
                }
            }
        }
    }

    let res = (None, false);
    *last_gpu = Some((None, false, now));
    res
}

pub fn select_network_interface(route_content: &str, dev_content: &str) -> Option<String> {
    // 1. Look for default route (Destination 00000000)
    for line in route_content.lines().skip(1) {
        let parts: Vec<&str> = line.split_whitespace().collect();
        if parts.len() >= 2 && parts[1] == "00000000" {
            let iface = parts[0];
            if is_valid_interface(iface) {
                return Some(iface.to_string());
            }
        }
    }

    // 2. Fallback to first non-virtual physical interface from /proc/net/dev
    for line in dev_content.lines().skip(2) {
        if let Some((iface, _)) = line.split_once(':') {
            let clean_iface = iface.trim();
            if is_valid_interface(clean_iface) {
                return Some(clean_iface.to_string());
            }
        }
    }

    None
}

fn is_valid_interface(iface: &str) -> bool {
    !(iface == "lo"
        || iface.starts_with("docker")
        || iface.starts_with("veth")
        || iface.starts_with("br-")
        || iface.starts_with("virbr")
        || iface.starts_with("tailscale")
        || iface.starts_with("tun")
        || iface.starts_with("tap")
        || iface.starts_with("wg"))
}

pub fn sample_network(
    interface: Option<&str>,
    dev_content: &str,
    last_net: &mut Option<(u64, u64, Instant)>,
    now: Instant,
) -> (f32, f32) {
    let target_iface = match interface {
        Some(i) => i,
        None => return (0.0, 0.0),
    };

    let mut curr_rx = 0u64;
    let mut curr_tx = 0u64;
    let mut found = false;

    for line in dev_content.lines().skip(2) {
        if let Some((iface, stats)) = line.split_once(':') {
            if iface.trim() == target_iface {
                let cols: Vec<&str> = stats.split_whitespace().collect();
                if cols.len() >= 9 {
                    curr_rx = cols[0].parse().unwrap_or(0);
                    curr_tx = cols[8].parse().unwrap_or(0);
                    found = true;
                    break;
                }
            }
        }
    }

    if !found {
        return (0.0, 0.0);
    }

    let mut rx_rate = 0.0f32;
    let mut tx_rate = 0.0f32;

    if let Some((prev_rx, prev_tx, prev_time)) = *last_net {
        let elapsed = now.duration_since(prev_time).as_secs_f32();
        if elapsed > 0.01 {
            // Decreased counter (wrap or reset) treated as 0 rate
            if curr_rx >= prev_rx {
                rx_rate = (curr_rx - prev_rx) as f32 / elapsed;
            }
            if curr_tx >= prev_tx {
                tx_rate = (curr_tx - prev_tx) as f32 / elapsed;
            }
        }
    }

    *last_net = Some((curr_rx, curr_tx, now));
    (rx_rate, tx_rate)
}

pub fn parse_nmcli_wifi_output(output: &str) -> Option<(String, u8)> {
    for line in output.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }

        // Tokenize line respecting \: escaping
        let mut tokens: Vec<String> = Vec::new();
        let mut current = String::new();
        let mut chars = trimmed.chars().peekable();

        while let Some(c) = chars.next() {
            if c == '\\' {
                if let Some(&next_c) = chars.peek() {
                    if next_c == ':' {
                        current.push(':');
                        chars.next();
                        continue;
                    }
                }
                current.push('\\');
            } else if c == ':' {
                tokens.push(current);
                current = String::new();
            } else {
                current.push(c);
            }
        }
        tokens.push(current);

        if tokens.len() >= 3 && tokens[0] == "yes" {
            let ssid = if tokens[1].is_empty() {
                "Connected".to_string()
            } else {
                tokens[1].clone()
            };
            let signal: u8 = tokens[2].parse().unwrap_or(0).clamp(0, 100);
            return Some((ssid, signal));
        }
    }
    None
}

pub fn read_all_stats(state: &mut SamplerState, now: Instant) -> StatsSampleData {
    if state.sensors.is_none() {
        state.sensors = Some(discover_hwmon_sensors(Path::new("/sys/class/hwmon")));
    }
    let sensors = state.sensors.clone().unwrap();

    // 1. CPU
    let stat_str = fs::read_to_string("/proc/stat").unwrap_or_default();
    let (cpu_pct, cpu_cores) = sample_cpu(&stat_str, &mut state.last_cpu, &mut state.last_cores);

    // 2. Memory & Swap (sample swap every 10s or first time)
    let meminfo_str = fs::read_to_string("/proc/meminfo").unwrap_or_default();
    let (ram_used_bytes, ram_total_bytes, ram_pct, cur_swap_used, cur_swap_total, cur_swap_avail, cur_swap_pct) =
        sample_memory(&meminfo_str);

    let (swap_used_bytes, swap_total_bytes, swap_available, swap_pct) = match state.last_swap_sample {
        Some((used, total, avail, pct, t)) if now.duration_since(t).as_secs() < 10 => {
            (used, total, avail, pct)
        }
        _ => {
            state.last_swap_sample = Some((cur_swap_used, cur_swap_total, cur_swap_avail, cur_swap_pct, now));
            (cur_swap_used, cur_swap_total, cur_swap_avail, cur_swap_pct)
        }
    };

    // 3. Disk (sample disk every 10s or first time)
    let (disk_used_bytes, disk_total_bytes, disk_free_bytes, disk_pct) = match state.last_disk_sample {
        Some((used, total, free, pct, t)) if now.duration_since(t).as_secs() < 10 => {
            (used, total, free, pct)
        }
        _ => {
            let (u, t, f, p) = sample_disk("/");
            state.last_disk_sample = Some((u, t, f, p, now));
            (u, t, f, p)
        }
    };

    // 4. Temps
    let (cpu_temp_c, gpu_temp_c) = sample_temps(&sensors);

    // 5. GPU
    let (gpu_busy_pct, gpu_available) = sample_gpu(&sensors, &mut state.last_gpu_sample, now);

    // 6. Network
    let route_str = fs::read_to_string("/proc/net/route").unwrap_or_default();
    let dev_str = fs::read_to_string("/proc/net/dev").unwrap_or_default();
    let iface = select_network_interface(&route_str, &dev_str);
    let (net_rx_bytes_sec, net_tx_bytes_sec) =
        sample_network(iface.as_deref(), &dev_str, &mut state.last_net_bytes, now);

    let (net_interface, net_is_wireless) = match iface {
        Some(ref name) => {
            let is_wireless = Path::new(&format!("/sys/class/net/{name}/wireless")).exists()
                || name.starts_with("wl");
            (name.clone(), is_wireless)
        }
        None => ("Offline".to_string(), false),
    };

    StatsSampleData {
        cpu_pct,
        cpu_cores,
        ram_used_bytes,
        ram_total_bytes,
        ram_pct,
        swap_used_bytes,
        swap_total_bytes,
        swap_available,
        swap_pct,
        disk_used_bytes,
        disk_total_bytes,
        disk_free_bytes,
        disk_pct,
        cpu_temp_c,
        gpu_temp_c,
        gpu_busy_pct,
        gpu_available,
        net_rx_bytes_sec,
        net_tx_bytes_sec,
        net_interface,
        net_is_wireless,
    }
}

pub fn read_wifi_info() -> WifiInfo {
    if let Ok(out) = std::process::Command::new("nmcli")
        .args(["-t", "-f", "active,ssid,signal", "dev", "wifi"])
        .output()
    {
        if out.status.success() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            if let Some((ssid, signal_pct)) = parse_nmcli_wifi_output(&stdout) {
                return WifiInfo {
                    ssid,
                    signal_pct,
                    is_connected: true,
                };
            }
        }
    }

    WifiInfo {
        ssid: String::new(),
        signal_pct: 0,
        is_connected: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_ring_buffer_operations() {
        let mut rb: RingBuffer<f32, 5> = RingBuffer::new();
        assert_eq!(rb.len(), 0);
        assert!(rb.is_empty());
        assert_eq!(rb.latest(), None);
        assert_eq!(rb.to_vec(), Vec::<f32>::new());

        rb.push(10.0);
        rb.push(20.0);
        assert_eq!(rb.len(), 2);
        assert_eq!(rb.latest(), Some(20.0));
        assert_eq!(rb.to_vec(), vec![10.0, 20.0]);

        rb.push(30.0);
        rb.push(40.0);
        rb.push(50.0);
        assert_eq!(rb.len(), 5);
        assert_eq!(rb.to_vec(), vec![10.0, 20.0, 30.0, 40.0, 50.0]);

        // Wrap around: 60.0 overwrites 10.0
        rb.push(60.0);
        assert_eq!(rb.len(), 5);
        assert_eq!(rb.latest(), Some(60.0));
        assert_eq!(rb.to_vec(), vec![20.0, 30.0, 40.0, 50.0, 60.0]);
        assert_eq!(rb.max_value(), Some(60.0));

        rb.clear();
        assert_eq!(rb.len(), 0);
        assert!(rb.is_empty());
        assert_eq!(rb.latest(), None);
    }

    #[test]
    fn test_nmcli_parser_with_escaped_colons() {
        let sample = "no:OtherNet:30\nyes:My\\:Special\\:Wifi:85\nno:ThirdNet:20\n";
        let res = parse_nmcli_wifi_output(sample);
        assert_eq!(res, Some(("My:Special:Wifi".to_string(), 85)));

        // Empty SSID
        let empty_ssid_sample = "yes::55\n";
        let res_empty = parse_nmcli_wifi_output(empty_ssid_sample);
        assert_eq!(res_empty, Some(("Connected".to_string(), 55)));
    }

    #[test]
    fn test_interface_selection_and_fake_route() {
        let fake_route = "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\n\
wlan0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\n\
docker0\t00000000\t0101A8C0\t0003\t0\t0\t600\t00000000\n";

        let fake_dev = "Inter-|   Receive\n face |bytes\n    lo: 100\n wlan0: 500\n";

        let iface = select_network_interface(fake_route, fake_dev);
        assert_eq!(iface, Some("wlan0".to_string()));

        // Virtual filter check: if only docker0 has default route, fallback to physical
        let fake_route_virtual = "Iface\tDestination\tGateway\tFlags\n\
docker0\t00000000\t0101A8C0\t0003\n";
        let iface_fallback = select_network_interface(fake_route_virtual, fake_dev);
        assert_eq!(iface_fallback, Some("wlan0".to_string()));
    }

    #[test]
    fn test_hwmon_discovery_fake_sysfs() {
        let tmp = std::env::temp_dir().join(format!("fake_hwmon_{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let hwmon0 = tmp.join("hwmon0");
        fs::create_dir_all(&hwmon0).unwrap();

        fs::write(hwmon0.join("name"), "coretemp\n").unwrap();
        fs::write(hwmon0.join("temp1_label"), "Package id 0\n").unwrap();
        fs::write(hwmon0.join("temp1_input"), "54000\n").unwrap();

        let sensors = discover_hwmon_sensors(&tmp);
        assert_eq!(sensors.cpu_temp_path, Some(hwmon0.join("temp1_input")));

        let (cpu_temp, _) = sample_temps(&sensors);
        assert_eq!(cpu_temp, Some(54.0));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn test_sampler_idle_and_reset_baselines() {
        let mut state = SamplerState::new();
        state.last_cpu = Some((1000, 500));
        state.last_cores = vec![(100, 50)];
        state.last_net_bytes = Some((10000, 5000, Instant::now()));

        assert!(state.last_cpu.is_some());
        assert!(!state.last_cores.is_empty());
        assert!(state.last_net_bytes.is_some());

        state.reset_baselines();

        assert!(state.last_cpu.is_none());
        assert!(state.last_cores.is_empty());
        assert!(state.last_net_bytes.is_none());
        assert!(state.last_disk_sample.is_none());
        assert!(state.last_swap_sample.is_none());
        assert!(state.last_gpu_sample.is_none());
    }
}
