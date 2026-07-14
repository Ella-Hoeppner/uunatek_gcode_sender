use serialport::SerialPort;
use std::collections::VecDeque;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::time::Duration;

// GRBL's serial receive buffer size in bytes.
const GRBL_RX_BUFFER_SIZE: usize = 127;

struct GcodeSender {
  reader: BufReader<Box<dyn SerialPort>>,
}

impl GcodeSender {
  fn new(port_name: &str) -> io::Result<Self> {
    println!("Attempting to connect to {}...", port_name);

    let port = serialport::new(port_name, 115200)
      .timeout(Duration::from_secs(40))
      .open()?;

    let mut sender = GcodeSender {
      reader: BufReader::new(port),
    };

    // Drain any startup messages GRBL may have sent on connect, and clear any
    // stale bytes left in the OS receive buffer from a previous connection.
    sender.drain_pending()?;

    println!("Connected successfully!");
    Ok(sender)
  }

  // Send a soft-reset to GRBL and drain all startup messages.
  //
  // The soft-reset character (0x18 / Ctrl-X) is a GRBL realtime command
  // processed immediately regardless of state — it clears safety-door alarm,
  // hold, or any other stuck state that can occur on fresh power-on. GRBL
  // responds by re-sending its startup message (~300ms later), so we use a
  // 500ms timeout to catch that before declaring the drain done.
  fn drain_pending(&mut self) -> io::Result<()> {
    self.reader.get_mut().write_all(b"\x18")?;
    self
      .reader
      .get_mut()
      .set_timeout(Duration::from_millis(500))?;
    loop {
      let mut line = String::new();
      match self.reader.read_line(&mut line) {
        Ok(0) | Err(_) => break,
        Ok(_) => {}
      }
    }
    self.reader.get_mut().set_timeout(Duration::from_secs(40))?;
    Ok(())
  }

  // Read lines from GRBL until we get a terminal response ('ok', 'error:N', or
  // 'ALARM:N'). Informational lines ('[VER:...]', '<Idle|...>', etc.) are
  // printed but don't count as an acknowledgment.
  fn read_response(&mut self) -> io::Result<String> {
    loop {
      let mut line = String::new();
      self.reader.read_line(&mut line)?;
      let trimmed = line.trim();
      if trimmed == "ok"
        || trimmed.starts_with("error:")
        || trimmed.starts_with("ALARM:")
        || trimmed.starts_with("[MSG:ERR:")
      {
        return Ok(line);
      }
      print!("  {}", line);
    }
  }

  fn send_gcode(&mut self, gcode: &str) -> io::Result<()> {
    print!("[{}] -> ", gcode);
    self
      .reader
      .get_mut()
      .write_all(format!("{}\n", gcode).as_bytes())?;
    let response = self.read_response()?;
    print!("{}", response);
    Ok(())
  }

  fn send_gcode_file(&mut self, filename: &str) -> io::Result<()> {
    println!("Sending gcode file: {}", filename);

    let file = File::open(filename)?;
    let file_reader = BufReader::new(file);

    // GRBL character-counting streaming protocol.
    //
    // Instead of send-one / wait-for-ok, we track how many bytes are currently
    // sitting in GRBL's receive buffer (sent but not yet acknowledged) and keep
    // sending as long as we won't exceed GRBL_RX_BUFFER_SIZE. This keeps
    // GRBL's look-ahead planner full so it can plan smooth, continuous motion
    // across many short segments without stopping between them.
    //
    // A stall is counted only when we have to block waiting for an ack. GRBL
    // often sends multiple oks in a burst; we drain those from BufReader's
    // internal buffer non-blockingly before deciding whether to block.
    let mut pending: VecDeque<(String, usize)> = VecDeque::new();
    let mut bytes_in_flight: usize = 0;
    let mut stall_count: usize = 0;
    let mut max_in_flight: usize = 0;

    for line in file_reader.lines() {
      let line = line?;
      let line_bytes = line.len() + 1; // +1 for the '\n'

      // Drain any oks already available without blocking (or near-instantly).
      // Check BufReader's internal buffer first (pure memory), then the OS
      // kernel receive buffer. A prior read_line may have loaded multiple oks
      // into BufReader in one syscall; bytes_to_read() catches oks still in
      // the OS that haven't been pulled into BufReader yet.
      loop {
        if self.reader.buffer().contains(&b'\n') {
          self.drain_one_ack(&mut pending, &mut bytes_in_flight)?;
        } else if self.reader.get_ref().bytes_to_read().unwrap_or(0) > 0 {
          self.drain_one_ack(&mut pending, &mut bytes_in_flight)?;
        } else {
          break;
        }
      }

      // If there still isn't room, block-wait for acks until there is.
      if bytes_in_flight + line_bytes > GRBL_RX_BUFFER_SIZE {
        stall_count += 1;
        eprintln!(
          "[stall #{stall_count}: {bytes_in_flight} bytes in flight, waiting for ack]"
        );
        while bytes_in_flight + line_bytes > GRBL_RX_BUFFER_SIZE {
          self.drain_one_ack(&mut pending, &mut bytes_in_flight)?;
        }
      }

      self
        .reader
        .get_mut()
        .write_all(format!("{}\n", line).as_bytes())?;
      pending.push_back((line, line_bytes));
      bytes_in_flight += line_bytes;
      max_in_flight = max_in_flight.max(bytes_in_flight);
    }

    // Drain all remaining acknowledgments.
    while !pending.is_empty() {
      self.drain_one_ack(&mut pending, &mut bytes_in_flight)?;
    }

    eprintln!(
      "[streaming stats: {stall_count} stalls, max {max_in_flight}/{GRBL_RX_BUFFER_SIZE} bytes in flight]"
    );
    println!("File sent successfully!");
    Ok(())
  }

  // Read from GRBL until one terminal response ('ok' / 'error:' / 'ALARM:')
  // arrives, then pop the oldest pending command and log the pair.
  // Info/status lines are printed and skipped.
  fn drain_one_ack(
    &mut self,
    pending: &mut VecDeque<(String, usize)>,
    bytes_in_flight: &mut usize,
  ) -> io::Result<()> {
    loop {
      let mut response = String::new();
      self.reader.read_line(&mut response)?;
      let trimmed = response.trim();

      if trimmed == "ok"
        || trimmed.starts_with("error:")
        || trimmed.starts_with("ALARM:")
      {
        if let Some((cmd, cmd_bytes)) = pending.pop_front() {
          print!("[{}] -> {}", cmd, response);
          *bytes_in_flight -= cmd_bytes;
        }
        return Ok(());
      }
      print!("  {}", response);
    }
  }
}

fn find_serial_ports() -> Vec<String> {
  let ports = serialport::available_ports().unwrap_or_default();

  ports
    .into_iter()
    .filter(|p| {
      p.port_name.contains("usbserial")
        || p.port_name.contains("wchusbserial")
        || p.port_name.contains("ttyUSB")
        || p.port_name.contains("ttyACM")
    })
    .map(|p| p.port_name)
    .collect()
}

enum PortSelection {
  Auto,
  Manual(String),
}

fn test_connection(port_name: &str) -> io::Result<()> {
  let mut sender = GcodeSender::new(port_name)?;

  // Send status query
  println!("\nSending status query ($I)...");
  sender.send_gcode("$I")?;

  // Send settings query
  println!("\nSending settings query ($$)...");
  sender.send_gcode("$$")?;

  println!("\nConnection closed.");
  Ok(())
}

fn run(port_selection: PortSelection, filename: &str) -> io::Result<()> {
  println!("=== Uunatek Plotter Controller ===\n");

  let port = match port_selection {
    PortSelection::Auto => {
      println!("Looking for serial ports...");
      let available_ports = find_serial_ports();

      if !available_ports.is_empty() {
        println!("Found ports: {:?}", available_ports);
        let port = &available_ports[0];
        println!("Using: {}\n", port);
        port.clone()
      } else {
        eprintln!("No serial ports found!");
        eprintln!("Please connect your plotter and try again.");
        std::process::exit(1);
      }
    }
    PortSelection::Manual(port_name) => {
      println!("Using manually specified port: {}\n", port_name);
      port_name
    }
  };

  // Test connection
  test_connection(&port)?;

  // Send the gcode file
  GcodeSender::new(&port)?.send_gcode_file(filename)?;

  Ok(())
}

fn main() -> io::Result<()> {
  run(PortSelection::Auto, "./final_plots/flow_5.gcode")
  // run(PortSelection::Auto, "./plotter_tests/x_paths_square.gcode")
}
