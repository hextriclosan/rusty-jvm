package samples.network.hostnames;

import java.net.InetAddress;
import java.net.UnknownHostException;
import java.util.Arrays;

/**
 * The name of this host and the addresses of a host by its name: the local host, the
 * addresses of `localhost`, an address that is written as numbers, and a name that no host
 * has. What the system knows of its hosts differs from machine to machine: the test
 * compares with the reference JVM on the same one.
 */
public class HostNamesExample {
    public static void main(String[] args) throws Exception {
        try {
            InetAddress local = InetAddress.getLocalHost();
            System.out.println("local host: " + local.getHostName() + " " + local.getHostAddress());
        } catch (UnknownHostException e) {
            System.out.println("local host: unknown");
        }

        InetAddress[] ofLocalhost = InetAddress.getAllByName("localhost");
        System.out.println("localhost: " + Arrays.toString(ofLocalhost));
        InetAddress first = InetAddress.getByName("localhost");
        System.out.println("the first: " + first + " loopback: " + first.isLoopbackAddress());

        // an address that is written as numbers is looked up nowhere
        System.out.println("numbers: " + InetAddress.getByName("192.0.2.7")
                + " " + InetAddress.getByName("2001:db8::7"));

        try {
            System.out.println(InetAddress.getByName("no such host"));
        } catch (UnknownHostException e) {
            System.out.println("no such host: " + e.getClass().getName());
        }
    }
}
