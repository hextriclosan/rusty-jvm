package samples.net.sockets;

import java.io.IOException;
import java.io.InputStream;
import java.io.OutputStream;
import java.net.BindException;
import java.net.ConnectException;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.net.ServerSocket;
import java.net.Socket;
import java.net.SocketTimeoutException;
import java.net.StandardSocketOptions;
import java.nio.ByteBuffer;
import java.nio.channels.ServerSocketChannel;
import java.nio.channels.SocketChannel;
import java.nio.charset.StandardCharsets;

/**
 * Connections of TCP on this machine: a server and a client in one program, each in a thread
 * of its own. First by the channels of `java.nio`, then by the sockets of `java.net`, then by
 * channels that do not wait. A port is one that the system gives, so the program shows only
 * what does not change with it.
 */
public class SocketsExample {
    private static final InetAddress LOOPBACK = InetAddress.getLoopbackAddress();

    public static void main(String[] args) throws Exception {
        channels();
        sockets();
        channelsThatDoNotWait();
        refused();
    }

    private static void channels() throws Exception {
        try (ServerSocketChannel server = ServerSocketChannel.open()) {
            server.bind(new InetSocketAddress(LOOPBACK, 0));
            InetSocketAddress listening = (InetSocketAddress) server.getLocalAddress();
            System.out.println("a server channel listens on " + listening.getAddress().getHostAddress()
                    + ", on a port of its own: " + (listening.getPort() > 0)
                    + ", reuses its address: " + server.getOption(StandardSocketOptions.SO_REUSEADDR));

            String[] reply = new String[2];
            Thread client = new Thread(() -> {
                try (SocketChannel channel = SocketChannel.open(listening)) {
                    InetSocketAddress remote = (InetSocketAddress) channel.getRemoteAddress();
                    reply[0] = "connected: " + channel.isConnected() + ", to the port of the server: "
                            + (remote.getPort() == listening.getPort());
                    channel.write(bytes("ping"));
                    // into two buffers, until the server ends its side
                    ByteBuffer[] buffers = {ByteBuffer.allocate(2), ByteBuffer.allocate(16)};
                    long total = 0;
                    for (long read = channel.read(buffers); read >= 0; read = channel.read(buffers)) {
                        total += read;
                    }
                    reply[1] = total + " bytes: " + text(buffers[0].flip()) + " and " + text(buffers[1].flip());
                } catch (IOException e) {
                    reply[1] = "failed: " + e;
                }
            }, "client");
            client.start();

            try (SocketChannel peer = server.accept()) {
                InetSocketAddress local = (InetSocketAddress) peer.getLocalAddress();
                InetSocketAddress remote = (InetSocketAddress) peer.getRemoteAddress();
                System.out.println("the server has a connection from " + remote.getAddress().getHostAddress()
                        + ", on its port: " + (local.getPort() == listening.getPort())
                        + ", from another port: " + (remote.getPort() != listening.getPort()));
                options(peer);

                ByteBuffer request = ByteBuffer.allocate(4);
                while (request.hasRemaining() && peer.read(request) >= 0) {
                    // a read gives what is there
                }
                System.out.println("the server read: " + text(request.flip()));
                // from two buffers in one write
                long written = peer.write(new ByteBuffer[] {bytes("PI"), bytes("NG!")});
                peer.shutdownOutput();
                // the client reads to the end and closes: that is the end for the server too
                System.out.println("the server wrote " + written + " bytes, and then read: "
                        + peer.read(ByteBuffer.allocate(1)));
            }
            client.join();
            System.out.println("the client was " + reply[0]);
            System.out.println("the client read " + reply[1]);
        }
    }

    private static void options(SocketChannel channel) throws IOException {
        channel.setOption(StandardSocketOptions.TCP_NODELAY, true);
        channel.setOption(StandardSocketOptions.SO_KEEPALIVE, true);
        int lingerBefore = channel.getOption(StandardSocketOptions.SO_LINGER);
        channel.setOption(StandardSocketOptions.SO_LINGER, 5);
        channel.setOption(StandardSocketOptions.SO_RCVBUF, 16 * 1024);
        System.out.println("options: no delay " + channel.getOption(StandardSocketOptions.TCP_NODELAY)
                + ", keep alive " + channel.getOption(StandardSocketOptions.SO_KEEPALIVE)
                + ", linger " + lingerBefore + " then " + channel.getOption(StandardSocketOptions.SO_LINGER)
                + ", a receive buffer of 16 K or more: "
                + (channel.getOption(StandardSocketOptions.SO_RCVBUF) >= 16 * 1024));
        channel.setOption(StandardSocketOptions.SO_LINGER, -1);
    }

    private static void sockets() throws Exception {
        try (ServerSocket server = new ServerSocket(0, 50, LOOPBACK)) {
            int port = server.getLocalPort();
            // a port that is taken
            try (ServerSocket second = new ServerSocket(port, 50, LOOPBACK)) {
                System.out.println("two servers on one port");
            } catch (BindException e) {
                System.out.println("the port is taken: " + e.getMessage());
            }
            // nobody comes in the time that is given
            server.setSoTimeout(50);
            try (Socket nobody = server.accept()) {
                System.out.println("somebody came");
            } catch (SocketTimeoutException e) {
                System.out.println("nobody came: " + e.getMessage());
            }
            server.setSoTimeout(0);

            String[] reply = new String[1];
            Thread client = new Thread(() -> {
                try (Socket socket = new Socket()) {
                    socket.connect(new InetSocketAddress(LOOPBACK, port), 10_000);
                    socket.setTcpNoDelay(true);
                    OutputStream out = socket.getOutputStream();
                    out.write("hello\n".getBytes(StandardCharsets.US_ASCII));
                    out.flush();
                    // waits for the answer, which comes after the server gave up a read
                    reply[0] = new String(socket.getInputStream().readNBytes(3), StandardCharsets.US_ASCII);
                } catch (IOException e) {
                    reply[0] = "failed: " + e;
                }
            }, "client");
            client.start();

            try (Socket peer = server.accept()) {
                System.out.println("a socket from " + peer.getInetAddress().getHostAddress()
                        + " to " + peer.getLocalAddress().getHostAddress()
                        + ", connected: " + peer.isConnected());
                InputStream in = peer.getInputStream();
                int first = in.read();
                // the rest of the line came with it, or comes right after
                while (in.available() < 5) {
                    Thread.sleep(1);
                }
                System.out.println("the server read '" + (char) first + "', and " + in.available()
                        + " more are there: " + new String(in.readNBytes(5), StandardCharsets.US_ASCII).trim());
                // nothing more comes, and a read with a limit of time gives up
                peer.setSoTimeout(50);
                try {
                    System.out.println("read " + in.read());
                } catch (SocketTimeoutException e) {
                    System.out.println("nothing more: " + e.getMessage());
                }
                peer.setSoTimeout(0);
                peer.getOutputStream().write("bye".getBytes(StandardCharsets.US_ASCII));
                // the client closes after it has the answer
                System.out.println("the end: " + in.read());
            }
            client.join();
            System.out.println("the client read: " + reply[0]);
        }
    }

    private static void channelsThatDoNotWait() throws Exception {
        try (ServerSocketChannel server = ServerSocketChannel.open();
                SocketChannel client = SocketChannel.open()) {
            server.bind(new InetSocketAddress(LOOPBACK, 0));
            server.configureBlocking(false);
            System.out.println("no connection yet: " + (server.accept() == null));

            client.configureBlocking(false);
            client.connect(server.getLocalAddress());
            while (!client.finishConnect()) {
                Thread.sleep(1);
            }
            SocketChannel accepted = server.accept();
            while (accepted == null) {
                Thread.sleep(1);
                accepted = server.accept();
            }
            try (SocketChannel peer = accepted) {
                peer.configureBlocking(false);
                ByteBuffer buffer = ByteBuffer.allocateDirect(8);
                System.out.println("connected with no wait: " + client.isConnected()
                        + ", nothing to read: " + peer.read(buffer));
                client.write(bytes("x"));
                while (peer.read(buffer) == 0) {
                    Thread.sleep(1);
                }
                System.out.println("then: " + (char) buffer.flip().get());
            }
        }
    }

    private static void refused() throws Exception {
        // the port of a server that is closed: nobody listens there
        InetSocketAddress nobody;
        try (ServerSocketChannel closed = ServerSocketChannel.open()) {
            closed.bind(new InetSocketAddress(LOOPBACK, 0));
            nobody = (InetSocketAddress) closed.getLocalAddress();
        }
        try (Socket socket = new Socket(LOOPBACK, nobody.getPort())) {
            System.out.println("connected to nobody");
        } catch (ConnectException e) {
            System.out.println("a socket: " + e.getClass().getSimpleName() + ", " + e.getMessage());
        }
        try (SocketChannel channel = SocketChannel.open(nobody)) {
            System.out.println("connected to nobody");
        } catch (ConnectException e) {
            System.out.println("a channel: " + e.getClass().getSimpleName() + ", " + e.getMessage());
        }
        // and a channel that does not wait learns it when it asks how the connect ended
        try (SocketChannel channel = SocketChannel.open()) {
            channel.configureBlocking(false);
            channel.connect(nobody);
            while (!channel.finishConnect()) {
                Thread.sleep(1);
            }
            System.out.println("connected to nobody");
        } catch (ConnectException e) {
            // some builds of the JDK add to the message which call failed
            System.out.println("a channel that does not wait: " + e.getClass().getSimpleName() + ", "
                    + e.getMessage().startsWith("Connection refused"));
        }
    }

    private static ByteBuffer bytes(String text) {
        return ByteBuffer.wrap(text.getBytes(StandardCharsets.US_ASCII));
    }

    private static String text(ByteBuffer buffer) {
        return StandardCharsets.US_ASCII.decode(buffer).toString();
    }
}
