// Runs the shared browser check through a real TURN relay on IPv4 loopback.
package main

import (
	"bufio"
	"crypto/rand"
	"crypto/tls"
	"encoding/json"
	"fmt"
	"log"
	"net"
	"os"
	"os/exec"
	"strconv"
	"sync/atomic"

	"github.com/pion/turn/v5"
)

func run(arguments []string) error {
	if len(arguments) == 0 {
		return fmt.Errorf("expected Node executable and browser fixture arguments")
	}
	const username = "syncwave-r0"
	const realm = "syncwave-r0"
	standalone := len(arguments) == 2 && arguments[0] == "--standalone-udp"
	bindAddress := "127.0.0.1:0"
	password := rand.Text()
	if standalone {
		port, err := strconv.ParseUint(arguments[1], 10, 16)
		if err != nil {
			return fmt.Errorf("invalid fixture relay port")
		}
		bindAddress = net.JoinHostPort("127.0.0.1", strconv.FormatUint(port, 10))
		password = os.Getenv("SYNCWAVE_R0_TURN_STANDALONE_PASSWORD")
		if len(password) < 32 {
			return fmt.Errorf("standalone TURN needs its private fixture credential")
		}
	}
	key := turn.GenerateAuthKey(username, realm, password)
	transport := os.Getenv("SYNCWAVE_R0_TURN_TRANSPORT")
	if transport == "" {
		transport = "udp"
	}
	if standalone && transport != "udp" {
		return fmt.Errorf("standalone restart test uses UDP")
	}
	relay := &turn.RelayAddressGeneratorStatic{
		RelayAddress: net.IPv4(127, 0, 0, 1),
		Address:      "127.0.0.1",
	}
	permission := func(_ net.Addr, peerIP net.IP) bool {
		return peerIP.Equal(net.IPv4(127, 0, 0, 1))
	}
	var opened atomic.Uint64
	var tlsHandshakes atomic.Uint64
	config := turn.ServerConfig{
		Realm: realm,
		AuthHandler: func(request *turn.RequestAttributes) (string, []byte, bool) {
			if request.Username != username {
				return "", nil, false
			}
			return username, key, true
		},
		EventHandler: turn.EventHandler{
			OnAllocationCreated: func(_, _ net.Addr, _, _, _ string, _ net.Addr, _ int) {
				opened.Add(1)
			},
		},
	}
	var address net.Addr
	var tlsHost string
	switch transport {
	case "udp":
		listener, err := net.ListenPacket("udp4", bindAddress)
		if err != nil {
			return err
		}
		defer listener.Close()
		address = listener.LocalAddr()
		config.PacketConnConfigs = []turn.PacketConnConfig{{
			PacketConn: listener, RelayAddressGenerator: relay, PermissionHandler: permission,
		}}
	case "tcp", "tls":
		listener, err := net.Listen("tcp4", "127.0.0.1:0")
		if err != nil {
			return err
		}
		defer listener.Close()
		address = listener.Addr()
		if transport == "tls" {
			tlsHost = os.Getenv("SYNCWAVE_R0_TURN_TLS_HOST")
			if tlsHost == "" {
				return fmt.Errorf("TLS requires a certificate hostname")
			}
			certificate, err := tls.LoadX509KeyPair(os.Getenv("SYNCWAVE_R0_TURN_TLS_CERT"), os.Getenv("SYNCWAVE_R0_TURN_TLS_KEY"))
			if err != nil {
				return err
			}
			if err = certificate.Leaf.VerifyHostname(tlsHost); err != nil {
				return err
			}
			listener = tls.NewListener(listener, &tls.Config{
				MinVersion: tls.VersionTLS12,
				GetCertificate: func(hello *tls.ClientHelloInfo) (*tls.Certificate, error) {
					if hello.ServerName != tlsHost {
						return nil, fmt.Errorf("unexpected TURN server name")
					}
					tlsHandshakes.Add(1)
					return &certificate, nil
				},
			})
		}
		config.ListenerConfigs = []turn.ListenerConfig{{
			Listener: listener, RelayAddressGenerator: relay, PermissionHandler: permission,
		}}
	default:
		return fmt.Errorf("unsupported TURN listener transport %q", transport)
	}
	server, err := turn.NewServer(config)
	if err != nil {
		return err
	}
	defer server.Close()

	if standalone {
		return serveStandalone(address.(*net.UDPAddr).Port, &opened)
	}

	client := exec.Command(arguments[0], arguments[1:]...)
	turnURL := "turn:" + address.String() + "?transport=" + transport
	if transport == "tls" {
		turnURL = "turns:" + net.JoinHostPort(tlsHost, strconv.Itoa(address.(*net.TCPAddr).Port)) + "?transport=tcp"
	}
	client.Env = append(os.Environ(),
		"SYNCWAVE_R0_TURN_URL="+turnURL,
		"SYNCWAVE_R0_TURN_USERNAME="+username,
		"SYNCWAVE_R0_TURN_PASSWORD="+password,
	)
	client.Stdin, client.Stdout, client.Stderr = os.Stdin, os.Stdout, os.Stderr
	err = client.Run()
	count := opened.Load()
	fmt.Fprintf(os.Stderr, "pion_turn_%s_allocations=%d\n", transport, count)
	if transport == "tls" {
		fmt.Fprintf(os.Stderr, "pion_turn_tls_certificate_presented=%d\n", tlsHandshakes.Load())
	}
	if err != nil {
		return err
	}
	if os.Getenv("SYNCWAVE_R0_TURN_EXPECT_REJECTION") == "true" {
		if transport != "tls" || count != 0 || tlsHandshakes.Load() == 0 {
			return fmt.Errorf("expected TLS certificate attempts and zero TURN allocations")
		}
	} else if count == 0 {
		return fmt.Errorf("TURN listener saw no allocation")
	}
	return nil
}

func serveStandalone(port int, opened *atomic.Uint64) error {
	output := json.NewEncoder(os.Stdout)
	if err := output.Encode(map[string]any{"type": "ready", "port": port}); err != nil {
		return err
	}
	input := bufio.NewScanner(os.Stdin)
	for input.Scan() {
		switch input.Text() {
		case "stats":
			if err := output.Encode(map[string]any{"type": "stats", "allocations": opened.Load()}); err != nil {
				return err
			}
		case "stop":
			return nil
		default:
			return fmt.Errorf("unknown standalone TURN command")
		}
	}
	return input.Err()
}

func main() {
	if err := run(os.Args[1:]); err != nil {
		log.Fatal(err)
	}
}
