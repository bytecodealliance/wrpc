package main

import (
	"context"
	"errors"
	"flag"
	"fmt"
	"io"
	"log"
	"log/slog"
	"net"
	"os"
	"os/signal"
	"syscall"

	app "wrpc.io/examples/go/wasi-keyvalue-server"
	server "wrpc.io/examples/go/wasi-keyvalue-server/bindings"
	wrpc "wrpc.io/go"
)

func serve(ctx context.Context, conn net.Conn, h *app.Handler) {
	defer conn.Close()
	lis := wrpc.NewListener(conn, conn)
	for {
		hdr, c, err := lis.Accept(ctx)
		if err == io.EOF {
			return
		}
		if err != nil {
			slog.Error("failed to accept invocation", "err", err)
			return
		}
		ok, err := server.Handle(ctx, hdr, c, h)
		if !ok {
			slog.Error("received an invocation of an unknown function", "instance", hdr.Instance, "name", hdr.Name)
			return
		}
		if err != nil {
			slog.Error("failed to serve invocation", "err", err)
			return
		}
	}
}

func run() error {
	addr := "[::1]:7761"
	if flag.NArg() > 0 {
		addr = flag.Arg(0)
	}
	l, err := net.Listen("tcp", addr)
	if err != nil {
		return fmt.Errorf("failed to listen on `%s`: %w", addr, err)
	}

	ctx, cancel := context.WithCancel(context.Background())
	defer cancel()

	h := &app.Handler{}
	go func() {
		for {
			conn, err := l.Accept()
			if err != nil {
				if !errors.Is(err, net.ErrClosed) {
					slog.Error("failed to accept connection", "err", err)
				}
				return
			}
			go serve(ctx, conn, h)
		}
	}()

	signalCh := make(chan os.Signal, 1)
	signal.Notify(signalCh, syscall.SIGINT)
	<-signalCh

	return l.Close()
}

func main() {
	flag.Parse()
	if err := run(); err != nil {
		log.Fatal(err)
	}
}
