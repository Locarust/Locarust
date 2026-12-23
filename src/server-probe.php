<?php
// Locarust server probe: upload next to your site, open it once in the browser, paste the text
// into Locarust (project settings → Server profile). It deletes itself after showing the values.
header('Content-Type: text/plain; charset=utf-8');
header('Cache-Control: no-store');
$keys = [
    'memory_limit', 'upload_max_filesize', 'post_max_size', 'max_execution_time', 'max_input_time',
    'max_input_vars', 'max_file_uploads', 'disable_functions', 'disable_classes', 'allow_url_fopen',
    'display_errors', 'error_reporting', 'short_open_tag', 'date.timezone', 'default_charset',
    'output_buffering', 'session.gc_maxlifetime', 'session.cookie_secure', 'zend.assertions',
    'opcache.enable', 'opcache.memory_consumption', 'realpath_cache_size',
];
echo '; Locarust server profile: ', $_SERVER['HTTP_HOST'] ?? php_uname('n'), ', ', date('Y-m-d H:i'), "\n";
echo '; ', php_uname('s'), ' ', php_uname('r'), ' / ', PHP_SAPI, "\n";
echo 'php = ', PHP_MAJOR_VERSION, '.', PHP_MINOR_VERSION, "\n";
echo 'php_version = ', PHP_VERSION, "\n";
foreach ($keys as $key) {
    $value = ini_get($key);
    if ($value === false) continue;
    $value = trim(str_replace(["\r", "\n"], ' ', (string) $value));
    echo $key, ' = ', $value, "\n";
}
$ext = array_map('strtolower', get_loaded_extensions());
$ext = array_map(fn($e) => $e === 'zend opcache' ? 'opcache' : $e, $ext);
// Built into PHP on Windows: not switchable there, so they stay out of the list.
$ext = array_diff($ext, ['core', 'date', 'filter', 'hash', 'json', 'pcre', 'random', 'reflection', 'spl', 'standard', 'cgi-fcgi', 'apache2handler', 'fpm-fcgi', 'litespeed', 'cli']);
sort($ext);
echo 'extensions = ', implode(', ', $ext), "\n";
// Folders PHP has to write to (next to the probe or one level up, e.g. when it sits in public/): can PHP write there?
$rw = [];
$ro = [];
foreach (['storage', 'bootstrap/cache', 'wp-content/uploads', 'wp-content/cache', 'var', 'cache', 'uploads', 'runtime', 'writable', 'public/uploads'] as $dir) {
    foreach ([__DIR__, dirname(__DIR__)] as $base) {
        if (!is_dir($base . '/' . $dir)) continue;
        if (is_writable($base . '/' . $dir)) $rw[] = $dir; else $ro[] = $dir;
        break;
    }
}
echo 'writable = ', implode(', ', $rw), "\n";
echo 'readonly = ', implode(', ', $ro), "\n";
@unlink(__FILE__);
