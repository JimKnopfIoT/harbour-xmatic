/* libwebrtc's desktop capture names two XTest calls; it never runs here and
 * Sailfish has no libXtst. Both answer "no extension". */
int XTestQueryExtension(void *display, int *event, int *error, int *major, int *minor)
{
    (void)display; (void)event; (void)error; (void)major; (void)minor;
    return 0;
}

int XTestGrabControl(void *display, int impervious)
{
    (void)display; (void)impervious;
    return 0;
}
