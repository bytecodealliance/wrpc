package main

import (
	"flag"
	"fmt"
	"log"
	"net"

	app "wrpc.io/examples/go/wasi-keyvalue-client"
	wrpc "wrpc.io/go"
)

func run() error {
	addr := "[::1]:7761"
	if flag.NArg() > 0 {
		addr = flag.Arg(0)
	}
	conn, err := net.Dial("tcp", addr)
	if err != nil {
		return fmt.Errorf("failed to connect to `%s`: %w", addr, err)
	}
	defer conn.Close()
	return app.Run(addr, wrpc.NewFramed(conn, conn))
}

func main() {
	flag.Parse()
	if err := run(); err != nil {
		log.Fatal(err)
	}
}
