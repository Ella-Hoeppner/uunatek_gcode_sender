use serialport::SerialPort;
use std::fs::File;
use std::io::{self, BufRead, BufReader, Write};
use std::time::Duration;

struct GcodeSender {
  reader: BufReader<Box<dyn SerialPort>>,
}

impl GcodeSender {
  fn new(port_name: &str) -> io::Result<Self> {
    println!("Attempting to connect to {}...", port_name);

    let port = serialport::new(port_name, 115200)
      .timeout(Duration::from_secs(40))
      .open()?;

    let mut reader = BufReader::new(port);

    for _ in 0..4 {
      reader.get_mut().write_all("?\n".as_bytes())?;
    }

    println!("Connected successfully!");
    Ok(GcodeSender { reader })
  }

  fn send_gcode(&mut self, gcode: &str) -> io::Result<()> {
    print!("[{}] -> ", gcode);

    self
      .reader
      .get_mut()
      .write_all(format!("{}\n", gcode).as_bytes())?;

    let mut response = String::new();
    self.reader.read_line(&mut response)?;

    print!("{}", response);
    Ok(())
  }

  fn send_gcode_file(&mut self, filename: &str) -> io::Result<()> {
    println!("Sending gcode file: {}", filename);

    let file = File::open(filename)?;
    let reader = BufReader::new(file);

    for line in reader.lines() {
      let line = line?;
      self.send_gcode(&line)?;
    }

    println!("File sent successfully!");
    Ok(())
  }
}

fn find_serial_ports() -> Vec<String> {
  let ports = serialport::available_ports().unwrap_or_default();

  ports
    .into_iter()
    .filter(|p| {
      p.port_name.contains("usbserial") || p.port_name.contains("wchusbserial")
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

  // Send the test gcode file
  GcodeSender::new(&port)?.send_gcode_file(filename)?;

  Ok(())
}

fn main() -> io::Result<()> {
  //run(PortSelection::Auto, "Gcode-test.gcode")
  //run(PortSelection::Auto, "../uunatek_plot_generator/plot.gcode")
  run(PortSelection::Auto, "./paper_outline.gcode")
  // PortSelection::Manual("/dev/tty.usbserial-110".to_string())
}
