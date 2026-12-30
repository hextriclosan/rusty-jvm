package samples.net.selectors;

import java.io.IOException;
import java.net.InetAddress;
import java.net.InetSocketAddress;
import java.nio.ByteBuffer;
import java.nio.channels.CancelledKeyException;
import java.nio.channels.ClosedSelectorException;
import java.nio.channels.Pipe;
import java.nio.channels.SelectionKey;
import java.nio.channels.Selector;
import java.nio.channels.ServerSocketChannel;
import java.nio.channels.SocketChannel;
import java.nio.charset.StandardCharsets;
import java.util.Iterator;
import java.util.TreeMap;

/**
 * Selectors: one thread waits for many channels. What a pipe is ready for, how a selector
 * that waits is woken, and a server that has all its connections in one thread, as the network
 * libraries have it.
 */
public class SelectorsExample {
    private static final InetAddress LOOPBACK = InetAddress.getLoopbackAddress();
    private static final int CLIENTS = 5;

    public static void main(String[] args) throws Exception {
        pipe();
        wakeups();
        connect();
        echo();
    }

    private static void pipe() throws IOException {
        Pipe pipe = Pipe.open();
        try (Selector selector = Selector.open(); Pipe.SourceChannel source = pipe.source();
                Pipe.SinkChannel sink = pipe.sink()) {
            source.configureBlocking(false);
            sink.configureBlocking(false);
            SelectionKey toRead = source.register(selector, SelectionKey.OP_READ, "the source");
            SelectionKey toWrite = sink.register(selector, SelectionKey.OP_WRITE);
            System.out.println("a pipe: " + selector.keys().size() + " keys, ready " + selector.selectNow()
                    + ", to write: " + toWrite.isWritable() + ", to read: " + toRead.isReadable());

            // no more interest in a write, and nothing to read yet
            toWrite.interestOps(0);
            selector.selectedKeys().clear();
            System.out.println("nothing in 20 ms: " + selector.select(20));

            sink.write(ByteBuffer.wrap(new byte[] {1, 2, 3}));
            System.out.println("written: " + selector.select() + " ready, " + toRead.attachment()
                    + ": " + selector.selectedKeys().contains(toRead));
            ByteBuffer read = ByteBuffer.allocate(8);
            source.read(read);
            selector.selectedKeys().clear();
            System.out.println("read " + read.position() + " bytes, then ready: " + selector.selectNow());

            // the end of the pipe is something to read
            sink.close();
            System.out.println("the other end closed: " + selector.select() + " ready, read "
                    + source.read(read) + ", keys: " + selector.keys().size());

            toRead.cancel();
            selector.selectNow();
            System.out.println("cancelled: valid " + toRead.isValid() + ", keys: " + selector.keys().size());
            try {
                toRead.interestOps(SelectionKey.OP_READ);
            } catch (CancelledKeyException e) {
                System.out.println("a cancelled key: " + e.getClass().getSimpleName());
            }
        }
    }

    private static void wakeups() throws Exception {
        Selector selector = Selector.open();
        // a wakeup before the wait ends that wait
        selector.wakeup();
        System.out.println("woken before: " + selector.select());

        Thread waker = new Thread(() -> {
            sleep(30);
            selector.wakeup();
        });
        waker.start();
        System.out.println("woken by another thread: " + selector.select());
        waker.join();

        Thread waiting = Thread.currentThread();
        Thread interrupter = new Thread(() -> {
            sleep(30);
            waiting.interrupt();
        });
        interrupter.start();
        int ready = selector.select();
        // a join throws while the interrupt is there, if the other thread has not ended yet
        boolean interrupted = Thread.interrupted();
        interrupter.join();
        System.out.println("interrupted: " + ready + " " + interrupted);

        Thread closer = new Thread(() -> {
            sleep(30);
            try {
                selector.close();
            } catch (IOException e) {
                System.out.println("failed: " + e);
            }
        });
        closer.start();
        try {
            System.out.println("ready: " + selector.select());
        } catch (ClosedSelectorException e) {
            System.out.println("closed while it waits: " + e.getClass().getSimpleName());
        }
        closer.join();
        System.out.println("open: " + selector.isOpen());
    }

    private static void connect() throws IOException {
        try (Selector selector = Selector.open(); ServerSocketChannel server = ServerSocketChannel.open();
                SocketChannel client = SocketChannel.open()) {
            server.bind(new InetSocketAddress(LOOPBACK, 0));
            client.configureBlocking(false);
            if (!client.connect(server.getLocalAddress())) {
                SelectionKey key = client.register(selector, SelectionKey.OP_CONNECT);
                selector.select();
                if (!key.isConnectable()) {
                    System.out.println("no connection");
                }
                client.finishConnect();
            }
            System.out.println("a connect that a selector waits for: " + client.isConnected());
        }
    }

    /** A server in this thread, which gives back in capitals what each client sends. */
    private static void echo() throws Exception {
        TreeMap<Integer, String> replies = new TreeMap<>();
        Thread[] clients = new Thread[CLIENTS];
        int connections = 0;
        int ended = 0;
        try (Selector selector = Selector.open(); ServerSocketChannel server = ServerSocketChannel.open()) {
            server.bind(new InetSocketAddress(LOOPBACK, 0));
            server.configureBlocking(false);
            server.register(selector, SelectionKey.OP_ACCEPT);
            InetSocketAddress address = (InetSocketAddress) server.getLocalAddress();
            for (int i = 0; i < CLIENTS; i++) {
                int number = i;
                clients[i] = new Thread(() -> {
                    String reply = client(address, number);
                    synchronized (replies) {
                        replies.put(number, reply);
                    }
                });
                clients[i].start();
            }
            while (ended < CLIENTS) {
                selector.select();
                Iterator<SelectionKey> keys = selector.selectedKeys().iterator();
                while (keys.hasNext()) {
                    SelectionKey key = keys.next();
                    keys.remove();
                    if (key.isAcceptable()) {
                        SocketChannel peer = server.accept();
                        if (peer != null) {
                            peer.configureBlocking(false);
                            peer.register(selector, SelectionKey.OP_READ, ByteBuffer.allocateDirect(64));
                            connections++;
                        }
                    } else if (!serve(key)) {
                        ended++;
                    }
                }
            }
        }
        for (Thread client : clients) {
            client.join();
        }
        System.out.println("connections: " + connections);
        replies.forEach((number, reply) -> System.out.println("client " + number + ": " + reply));
    }

    /** Goes on with the connection of the key. False when the client ended it. */
    private static boolean serve(SelectionKey key) throws IOException {
        SocketChannel peer = (SocketChannel) key.channel();
        ByteBuffer buffer = (ByteBuffer) key.attachment();
        if (key.isReadable()) {
            if (peer.read(buffer) < 0) {
                peer.close();
                return false;
            }
            buffer.flip();
            for (int i = 0; i < buffer.limit(); i++) {
                buffer.put(i, (byte) Character.toUpperCase(buffer.get(i)));
            }
            // written when the selector says that there is room
            key.interestOps(SelectionKey.OP_WRITE);
        } else if (key.isWritable()) {
            peer.write(buffer);
            if (!buffer.hasRemaining()) {
                buffer.clear();
                key.interestOps(SelectionKey.OP_READ);
            }
        }
        return true;
    }

    private static String client(InetSocketAddress address, int number) {
        StringBuilder reply = new StringBuilder();
        try (SocketChannel channel = SocketChannel.open(address)) {
            for (String word : new String[] {"hello ", "from ", "client " + number}) {
                channel.write(ByteBuffer.wrap(word.getBytes(StandardCharsets.US_ASCII)));
                ByteBuffer buffer = ByteBuffer.allocate(word.length());
                while (buffer.hasRemaining() && channel.read(buffer) >= 0) {
                    // until the whole word is back
                }
                reply.append(StandardCharsets.US_ASCII.decode(buffer.flip()));
            }
        } catch (IOException e) {
            return "failed: " + e;
        }
        return reply.toString();
    }

    private static void sleep(long millis) {
        try {
            Thread.sleep(millis);
        } catch (InterruptedException e) {
            Thread.currentThread().interrupt();
        }
    }
}
