// The addresses that reach everyone in the networks of this Mac.
#include <arpa/inet.h>
#include <ifaddrs.h>
#include <net/if.h>
#include <stdint.h>

// Fills in up to `most` addresses, as numbers. The result is how many.
int network_broadcasts(uint32_t *addresses, int most) {
    struct ifaddrs *all;
    if (getifaddrs(&all)) return 0;
    int count = 0;
    for (struct ifaddrs *one = all; one && count < most; one = one->ifa_next) {
        if (!one->ifa_addr || one->ifa_addr->sa_family != AF_INET) continue;
        if (!(one->ifa_flags & IFF_UP) || !(one->ifa_flags & IFF_BROADCAST) || !one->ifa_broadaddr) continue;
        addresses[count++] = ntohl(((struct sockaddr_in *)one->ifa_broadaddr)->sin_addr.s_addr);
    }
    freeifaddrs(all);
    return count;
}
